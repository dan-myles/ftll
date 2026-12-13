//! Socket Mode and Slack Web API. Production has no configurable endpoint. A test builds
//! its own API with a loopback listener, a plain WebSocket and dummy tokens.

use super::{Commander, Connection, Duration, SecretValue, Value, Weak, home, json, receive};
use futures_util::{SinkExt, StreamExt};
use tokio::time::timeout;
use tokio_websockets::{ClientBuilder, Connector, Limits, Message};

use ftll_protocol::settings::{self, SlackChoice, SlackList};

pub(super) const MAX_CURSOR: usize = 1024;
const PAGE_SIZE: usize = 20;
const LIMIT: usize = 128 * 1024;
const DEADLINE: Duration = Duration::from_secs(10);

pub(super) struct Api {
    client: reqwest::Client,
    base: String,
    connector: Connector,
}

impl Api {
    // Even a missing or invalid fixture address must never send tests to Slack.
    #[cfg(feature = "test-seams")]
    pub(super) fn slack() -> Option<Self> {
        let address = std::env::var("FTLL_TEST_SLACK_ADDR")
            .ok()?
            .parse::<std::net::SocketAddr>()
            .ok()?;
        (address.ip() == std::net::Ipv4Addr::LOCALHOST).then(|| Self::local(address))
    }

    #[cfg(not(feature = "test-seams"))]
    pub(super) fn slack() -> Option<Self> {
        let tls =
            rustls::ClientConfig::builder_with_provider(rustls::crypto::aws_lc_rs::default_provider().into())
                .with_safe_default_protocol_versions()
                .ok()?
                .with_root_certificates(rustls::RootCertStore::from_iter(
                    webpki_roots::TLS_SERVER_ROOTS.iter().cloned(),
                ))
                .with_no_client_auth();
        Some(Self {
            client: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(DEADLINE)
                .https_only(true)
                .build()
                .ok()?,
            base: "https://slack.com/api".into(),
            connector: Connector::Rustls(tokio_rustls::TlsConnector::from(std::sync::Arc::new(tls))),
        })
    }

    #[cfg(any(test, feature = "test-seams"))]
    pub(super) fn local(addr: std::net::SocketAddr) -> Self {
        assert!(addr.ip().is_loopback());
        Self {
            client: reqwest::Client::builder()
                .no_proxy()
                .timeout(DEADLINE)
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .unwrap(),
            base: format!("http://{addr}"),
            connector: Connector::Plain,
        }
    }

    async fn call(&self, method: &str, token: &SecretValue, body: &Value) -> Option<Value> {
        let request = self.client.post(format!("{}/{method}", self.base)).json(body);
        Self::request(request, token).await
    }

    async fn request(request: reqwest::RequestBuilder, token: &SecretValue) -> Option<Value> {
        let mut response = request
            .bearer_auth(token.expose())
            .send()
            .await
            .ok()?
            .error_for_status()
            .ok()?;
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.ok()? {
            if bytes.len() + chunk.len() > LIMIT {
                return None;
            }
            bytes.extend_from_slice(&chunk);
        }
        let value: Value = serde_json::from_slice(&bytes).ok()?;
        (value["ok"] == true).then_some(value)
    }

    pub(super) async fn list(
        &self,
        token: &SecretValue,
        list: SlackList,
        cursor: &str,
    ) -> Option<settings::Reply> {
        let choice = |id: &Value, name: &Value| {
            let id = id.as_str()?;
            let name = name.as_str()?.trim();
            if id.is_empty() || name.is_empty() || name.contains(char::is_control) {
                return None;
            }
            settings::def(list.key())?.check(&json!(id)).ok()?;
            Some(SlackChoice {
                id: id.to_owned(),
                name: name.chars().take(100).collect(),
            })
        };
        let (method, field) = match list {
            SlackList::Workspace => {
                let team = self.call("auth.test", token, &json!({})).await?;
                return Some(settings::Reply::SlackList {
                    choices: vec![choice(&team["team_id"], &team["team"])?],
                    next: None,
                });
            }
            SlackList::Channels => ("conversations.list", "channels"),
            SlackList::Members => ("users.list", "members"),
        };
        let mut request = self
            .client
            .get(format!("{}/{method}", self.base))
            .query(&[("limit", PAGE_SIZE)]);
        if list == SlackList::Channels {
            request = request.query(&[
                ("types", "public_channel,private_channel"),
                ("exclude_archived", "true"),
            ]);
        }
        if !cursor.is_empty() {
            request = request.query(&[("cursor", cursor)]);
        }
        let page = Self::request(request, token).await?;
        let choices = page[field]
            .as_array()?
            .iter()
            .take(PAGE_SIZE)
            .filter_map(|row| {
                if row["deleted"] == true
                    || row["is_bot"] == true
                    || row["is_archived"] == true
                    || row["id"] == "USLACKBOT"
                {
                    return None;
                }
                [&row["profile"]["display_name"], &row["real_name"], &row["name"]]
                    .into_iter()
                    .find_map(|name| choice(&row["id"], name))
            })
            .collect();
        let next = page["response_metadata"]["next_cursor"]
            .as_str()
            .filter(|s| {
                !s.is_empty() && *s != cursor && s.len() <= MAX_CURSOR && !s.contains(char::is_control)
            })
            .map(str::to_owned);
        Some(settings::Reply::SlackList { choices, next })
    }

    pub(super) async fn serve(&self, weak: &Weak<Commander>, config: &Connection) -> Option<()> {
        let identity = self.call("auth.test", &config.bot, &json!({})).await?;
        if identity["team_id"] != config.binding.team {
            return None;
        }
        let open = self
            .call("apps.connections.open", &config.app, &json!({}))
            .await?;
        let url = reqwest::Url::parse(open["url"].as_str()?).ok()?;
        let allowed = url.scheme() == "wss"
            && url.host_str()?.ends_with(".slack.com")
            && url.port_or_known_default() == Some(443);
        #[cfg(any(test, feature = "test-seams"))]
        let allowed = if matches!(self.connector, Connector::Plain) {
            url.scheme() == "ws" && url.host_str()? == "127.0.0.1"
        } else {
            allowed
        };
        if !allowed {
            return None;
        }
        let client = ClientBuilder::new()
            .uri(url.as_str())
            .ok()?
            .limits(Limits::default().max_payload_len(Some(LIMIT)))
            .connector(&self.connector);
        let (mut socket, _) = timeout(DEADLINE, client.connect()).await.ok()?.ok()?;
        // Publishing the Home tab can take longer than Slack's acknowledgement window.
        // Keep reading frames while one HTTP update is in flight, and cancel both together.
        let publish = self.publish(weak, config);
        tokio::pin!(publish);
        loop {
            tokio::select! {
                result = &mut publish => return result,
                incoming = socket.next() => {
                    let frame = incoming?.ok()?;
                    if frame.is_close() { return None }
                    let Some(text) = frame.as_text() else { continue };
                    let envelope: Value = serde_json::from_str(text).ok()?;
                    if envelope["type"] == "disconnect" { return Some(()) }
                    let Some(id) = envelope["envelope_id"].as_str() else { continue };
                    let ack = json!({"envelope_id":id}).to_string();
                    let binding = config.binding.clone();
                    weak.upgrade()?.with(move |inner| receive(&mut inner.core, &binding, &envelope)).await.ok()?;
                    timeout(DEADLINE, socket.send(Message::text(ack))).await.ok()?.ok()?;
                }
            }
        }
    }

    async fn publish(&self, weak: &Weak<Commander>, config: &Connection) -> Option<()> {
        let mut queue = weak.upgrade()?.queue_signal().subscribe();
        let mut hubs = weak.upgrade()?.hub_signal().subscribe();
        let mut last = Value::Null;
        let mut refresh = true;
        let mut tick = tokio::time::interval(Duration::from_secs(2));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                result = queue.changed() => { result.ok()?; refresh = true; }
                result = hubs.changed() => { result.ok()?; refresh = true; }
                _ = tick.tick(), if refresh => {
                    refresh = false;
                    let binding = config.binding.clone();
                    let next = weak.upgrade()?.read(move |core| home(core, &binding)).await.ok()??;
                    if last != next {
                        self.call("views.publish", &config.bot, &next).await?;
                        last = next;
                    }
                }
            }
        }
    }
}
