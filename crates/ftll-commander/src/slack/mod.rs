//! One Slack workspace, member and channel per commander. A mention binds that conversation
//! to a project's swarm. Only its notices appear in the member's Slack Home, never approvals,
//! private questions or arbitrary thread text. Socket Mode needs no inbound port.

mod socket;
#[cfg(test)]
mod tests;

use std::sync::Weak;
use std::time::Duration;

use ftll_protocol::hub::{
    InboxKind,
    outbox::{Notice, NoticeId},
};
use ftll_protocol::queue::Answer;
use ftll_protocol::{ProjectId, config::SecretValue};
use ftll_store::Subject;
use rusqlite::params;
use serde_json::{Value, json};

use crate::{Commander, core::Core, hub, loadout, settings};

pub(crate) const SLACK: Subject = Subject {
    name: "slack",
    steps: &["CREATE TABLE slack_threads (
        binding TEXT NOT NULL, root TEXT NOT NULL, at INTEGER NOT NULL,
        PRIMARY KEY(binding, root)
    );"],
    legacy: &[],
};

#[derive(Clone, PartialEq, Eq)]
struct Binding {
    team: String,
    user: String,
    channel: String,
    project: ProjectId,
}

impl Binding {
    fn read(core: &Core) -> crate::Result<Option<Self>> {
        let values = settings::store::load(core.conn())?;
        let get = |k| values.resolve(k, None, None).value;
        if get("slack.enabled") != true {
            return Ok(None);
        }
        let text = |k| get(k).as_str().unwrap_or_default().to_owned();
        let binding = Binding {
            team: text("slack.team"),
            channel: text("slack.channel"),
            user: text("slack.user"),
            project: ProjectId(text("slack.project")),
        };
        if binding.team.is_empty()
            || binding.user.is_empty()
            || binding.channel.is_empty()
            || binding.project.as_str().is_empty()
            || !hub::load(core.conn(), &binding.project)?.is_some_and(|r| r.enabled)
        {
            return Ok(None);
        }
        Ok(Some(binding))
    }

    fn key(&self) -> String {
        format!("{}/{}/{}/{}", self.team, self.user, self.channel, self.project)
    }
}

const APP: &str = "SLACK_APP_TOKEN";
const BOT: &str = "SLACK_BOT_TOKEN";

struct Connection {
    binding: Binding,
    app: SecretValue,
    bot: SecretValue,
}

async fn tokens(commander: &Commander) -> Option<(SecretValue, SecretValue)> {
    let (app, bot) = commander
        .read(|core| {
            let mut vault = loadout::store::secrets(core.conn()).ok()?;
            Some((vault.remove(APP)?.sealed, vault.remove(BOT)?.sealed))
        })
        .await?;
    let key = commander.loadouts().sealer().await.ok()?;
    let app = SecretValue(key.open(APP, &app).ok()?);
    let bot = SecretValue(key.open(BOT, &bot).ok()?);
    if !app.expose().starts_with("xapp-") || !bot.expose().starts_with("xoxb-") {
        return None;
    }
    Some((app, bot))
}

async fn connection(commander: &Commander) -> Option<Connection> {
    let binding = commander.read(|core| Binding::read(core).ok().flatten()).await?;
    let (app, bot) = tokens(commander).await?;
    Some(Connection { binding, app, bot })
}

/// An explicit admin request during setup, before Socket Mode is enabled. Never start
/// the bridge, write a setting or send anything to a channel from the picker.
pub(crate) async fn choices(
    commander: &Commander,
    list: ftll_protocol::settings::SlackList,
    cursor: &str,
) -> Result<ftll_protocol::settings::Reply, ftll_protocol::RpcError> {
    use ftll_protocol::{ErrorCode, RpcError};
    let bad = |message| RpcError::new(ErrorCode::BadRequest, message);
    if cursor.len() > socket::MAX_CURSOR || cursor.contains(char::is_control) {
        return Err(bad("Invalid Slack page."));
    }
    let (_, bot) = tokens(commander).await.ok_or_else(|| {
        bad("Save SLACK_APP_TOKEN and SLACK_BOT_TOKEN in the commander vault, or enter the ID.")
    })?;
    let unavailable = || bad("Could not read Slack. Check the bot's permissions or enter the ID.");
    socket::Api::slack()
        .ok_or_else(unavailable)?
        .list(&bot, list, cursor)
        .await
        .ok_or_else(unavailable)
}

pub(crate) async fn run(weak: Weak<Commander>) {
    let Some(commander) = weak.upgrade() else { return };
    let mut changes = commander.loadouts().subscribe();
    let mut hubs = commander.hub_signal().subscribe();
    drop(commander);
    loop {
        let Some(commander) = weak.upgrade() else { return };
        // When disabled, even a busy swarm must not keep waking this driver.
        let enabled = commander
            .read(|core| {
                settings::store::load(core.conn())
                    .is_ok_and(|values| values.resolve("slack.enabled", None, None).value == true)
            })
            .await;
        if !enabled {
            drop(commander);
            if changes.changed().await.is_err() {
                return;
            }
            continue;
        }
        let ready = connection(&commander).await;
        drop(commander);
        let Some(config) = ready else {
            tokio::select! {
                result = changes.changed() => if result.is_err() { return },
                result = hubs.changed() => if result.is_err() { return },
            }
            continue;
        };
        let attempt = async {
            if let Some(api) = socket::Api::slack() {
                api.serve(&weak, &config).await;
            }
            tracing::warn!("Slack Socket Mode disconnected. Retrying in 30 seconds.");
            tokio::time::sleep(Duration::from_secs(30)).await;
        };
        tokio::select! {
            biased;
            result = changes.changed() => if result.is_err() { return },
            () = attempt => {}
        }
    }
}

/// Called under the core lock before acknowledging an envelope. The unique inbox origin
/// also covers Slack delivering a mention as a message in the same conversation.
fn receive(core: &mut Core, binding: &Binding, envelope: &Value) -> crate::Result<()> {
    if Binding::read(core)?.as_ref() != Some(binding) {
        return Ok(());
    }
    let body = &envelope["payload"];
    if envelope["type"] == "interactive" {
        if body["type"] != "block_actions"
            || body["team"]["id"] != binding.team
            || body["user"]["id"] != binding.user
            || body["view"]["type"] != "home"
        {
            return Ok(());
        }
        let action = &body["actions"][0];
        let Some(value) = action["value"].as_str() else {
            return Ok(());
        };
        let Ok((scope, id, index)) = serde_json::from_str::<(String, NoticeId, Option<usize>)>(value) else {
            return Ok(());
        };
        if scope != binding.key() {
            return Ok(());
        }
        let Some(notice) = hub::outbox::load(core.conn(), &id)? else {
            return Ok(());
        };
        if notice.project != binding.project || notice.answer.is_some() || !notice.level.queued() {
            return Ok(());
        }
        let answer = match index {
            Some(i) => {
                let Some(text) = notice.options.get(i) else {
                    return Ok(());
                };
                Answer::Text { text: text.clone() }
            }
            None if !notice.asks() => Answer::Dismiss,
            None => return Ok(()),
        };
        if crate::queue::answer(core, &format!("notice:{id}"), answer, ftll_store::now()).is_ok() {
            core.queue_signal().bump();
            core.hub_signal().bump();
        }
        return Ok(());
    }
    let event = &body["event"];
    if envelope["type"] != "events_api"
        || body["team_id"] != binding.team
        || event["user"] != binding.user
        || event["channel"] != binding.channel
        || !event["bot_id"].is_null()
        || !event["subtype"].is_null()
    {
        return Ok(());
    }
    let mention = event["type"] == "app_mention";
    if !mention && event["type"] != "message" {
        return Ok(());
    }
    let Some(ts) = event["ts"].as_str() else {
        return Ok(());
    };
    let root = event["thread_ts"].as_str().unwrap_or(ts);
    let Some(text) = event["text"].as_str() else {
        return Ok(());
    };
    let valid =
        |s: &str| !s.is_empty() && s.len() <= 32 && s.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    if !valid(ts) || !valid(root) || text.trim().is_empty() || text.len() > 4096 {
        return Ok(());
    }
    let key = binding.key();
    let now = ftll_store::now();
    core.write(Vec::new(), |tx| {
        if mention {
            tx.execute(
                "INSERT OR IGNORE INTO slack_threads VALUES (?1, ?2, ?3)",
                params![key, root, now],
            )?;
            tx.execute(
                "DELETE FROM slack_threads WHERE rowid IN (
                SELECT rowid FROM slack_threads ORDER BY at DESC, rowid DESC LIMIT -1 OFFSET 256)",
                [],
            )?;
        } else if root == ts
            || !tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM slack_threads WHERE binding = ?1 AND root = ?2)",
                params![key, root],
                |row| row.get::<_, bool>(0),
            )?
        {
            return Ok(());
        }
        hub::inbox::insert(
            tx,
            &binding.project,
            InboxKind::ManualWake,
            None,
            None,
            &format!("Slack thread {root}: {text}"),
            "",
            &format!("slack:{key}:{ts}"),
            now,
        )?;
        Ok(())
    })?;
    core.hub_signal().bump();
    Ok(())
}

/// Slack Home is a replacement view. Replaying it after a lost response posts no duplicate.
fn home(core: &Core, binding: &Binding) -> crate::Result<Option<Value>> {
    if Binding::read(core)?.as_ref() != Some(binding) {
        return Ok(None);
    }
    let mut query = core.conn().prepare(
        "SELECT json FROM queue_notices WHERE project = ?1 AND answered = 0
         AND level IN ('attention','urgent') ORDER BY at DESC, id LIMIT 10",
    )?;
    let rows = query.query_map([binding.project.as_str()], |row| row.get::<_, String>(0))?;
    let mut blocks = vec![json!({"type":"header","text":{"type":"plain_text","text":"Waiting on you"}})];
    for row in rows {
        let notice: Notice = serde_json::from_str(&row?)?;
        blocks.push(json!({"type":"section","text":{"type":"plain_text","text":notice.title}}));
        let button = |index: Option<usize>, label: &str| {
            let value = json!([binding.key(), notice.id, index]).to_string();
            json!({"type":"button", "text":{"type":"plain_text","text":label},
                "action_id":format!("answer-{}",index.unwrap_or_default()),"value":value})
        };
        let buttons: Vec<Value> = if notice.asks() {
            if notice.options.iter().any(|o| o.chars().count() > 75) {
                blocks.push(json!({"type":"context","elements":[{"type":"plain_text","text":"Open FTLL to answer this question."}]}));
                continue;
            }
            notice
                .options
                .iter()
                .enumerate()
                .map(|(i, o)| button(Some(i), o))
                .collect()
        } else {
            vec![button(None, "Dismiss")]
        };
        blocks.push(json!({"type":"actions","elements":buttons}));
    }
    if blocks.len() == 1 {
        blocks.push(json!({"type":"section","text":{"type":"plain_text","text":"No notices waiting."}}));
    }
    Ok(Some(
        json!({"user_id":binding.user, "view":{"type":"home","blocks":blocks}}),
    ))
}
