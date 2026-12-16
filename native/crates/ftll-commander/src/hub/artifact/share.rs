//! One read-only link per immutable version on this commander's existing LAN
//! listener. Keep only the bytes that passed the scan. Revocation, expiry and restart
//! all discard access. No link, response body or token goes into the log.

use super::Refused;
use crate::Commander;
use ftll_protocol::hub::artifact::{self as wire, Kind, Share};
use ftll_protocol::{ErrorCode, Millis, ProjectId, Reply, RequestId, RpcError};
use http_body_util::Full;
use hyper::{Method, Response, StatusCode, body::Bytes, header};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

pub const PREFIX: &str = "/shared/";
const DAY: Millis = 86_400_000;
const MAX_BYTES: usize = 32 * 1024 * 1024;
type Key = (ProjectId, String, u64);

struct Page {
    token: String,
    mime: &'static str,
    body: Bytes,
    comments: u32,
}

struct Slot {
    generation: String,
    changed_by: Option<RequestId>,
    expires: Millis,
    page: Option<Page>,
}

#[derive(Default)]
pub(crate) struct Shares(Mutex<HashMap<Key, Slot>>);

fn random() -> Result<String, RpcError> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes)
        .map_err(|_| RpcError::new(ErrorCode::Internal, "Could not make a share link."))?;
    Ok(crate::blobs::hex(&bytes))
}

/// Refuse common credential formats and assignments. Only text that can be scanned is eligible.
/// This is a backstop. The person sharing still needs to check the content.
fn sensitive(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    if [
        "private key-----",
        "authorization:",
        "bearer ",
        "ghp_",
        "github_pat_",
        "xapp-",
        "xoxb-",
        "xoxp-",
        "op://",
        "postgres://",
        "postgresql://",
        "mongodb://",
        "://user:",
    ]
    .iter()
    .any(|prefix| text.contains(prefix))
    {
        return true;
    }
    // Avoid treating ordinary words like “task-list” as keys.
    if text
        .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '-' | '_'))
        .any(|word| {
            (word.starts_with("sk-") && word.len() >= 16) || (word.starts_with("akia") && word.len() == 20)
        })
        || text.split("://").skip(1).any(|url| {
            let authority = url
                .split(['/', '?', '#', ' ', '\n', '\t'])
                .next()
                .unwrap_or_default();
            authority
                .split_once('@')
                .is_some_and(|(user, _)| user.contains(':'))
        })
    {
        return true;
    }
    text.lines().any(|line| {
        let assignment = line.contains([':', '=']);
        assignment
            && [
                "password",
                "passwd",
                "token",
                "api_key",
                "api-key",
                "apikey",
                "api key",
                "secret",
                "access_key",
                "cookie",
                "credential",
            ]
            .iter()
            .any(|word| line.contains(word))
    })
}

fn page(
    blobs: &crate::blobs::Blobs,
    version: &wire::Version,
    comments: Vec<wire::Comment>,
) -> Result<Page, Refused> {
    let Some(text) = super::body_text(blobs, version)? else {
        return Err(Refused::bad("Images cannot be checked for secrets."));
    };
    if sensitive(&text) || sensitive(&version.title) {
        return Err(Refused::bad(
            "This version may contain a secret. Remove it and publish a new version.",
        ));
    }
    // Share only the comment text. A quote or thread link could expose
    // another revision or a path that the person did not choose to share.
    let mut review = String::new();
    for comment in &comments {
        if sensitive(&comment.text) {
            return Err(Refused::bad(
                "A review comment may contain a secret. Share without comments.",
            ));
        }
        if review.is_empty() {
            review.push_str("\n\nReview comments");
        }
        review.push_str("\n\n");
        review.push_str(&comment.text);
    }
    let (body, mime) = match version.kind {
        Kind::Html => {
            let mut doc = ftll_visual::html_document(&text, ftll_visual::Theme::Light)
                .map_err(|_| Refused::bad("This HTML version cannot be displayed."))?;
            if !review.is_empty() {
                let escaped = review
                    .replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;");
                let Some(end) = doc.rfind("</body>") else {
                    return Err(Refused::bad("This HTML version cannot be displayed."));
                };
                doc.insert_str(end, &format!("<pre>{escaped}</pre>"));
            }
            (
                ftll_visual::page::browser_page(&version.title, &doc),
                "text/html; charset=utf-8",
            )
        }
        Kind::Markdown | Kind::Json => (text + &review, "text/plain; charset=utf-8"),
        _ => return Err(Refused::bad("Share a Markdown, HTML or JSON version.")),
    };
    Ok(Page {
        token: random().map_err(|e| Refused::new(e.code, e.message))?,
        mime,
        body: body.into(),
        comments: comments.len() as u32,
    })
}

pub async fn command(
    commander: &Arc<Commander>,
    id: RequestId,
    project: ProjectId,
    slug: String,
    version: u64,
    share: Share,
) -> Result<Reply, RpcError> {
    let base = super::page::base(commander)?;
    let key = (project, slug, version);
    let wanted = key.clone();
    let through = match &share {
        Share::CreateWithComments { through, .. } => Some(*through),
        _ => None,
    };
    let (shown, comments) = commander
        .read(move |core| {
            let shown = super::version(core.conn(), &wanted.0, &wanted.1, Some(wanted.2))?;
            let mut review = Vec::new();
            if let Some(last) = through {
                review = super::comments(core.conn(), &wanted.0, &wanted.1)?;
                review.retain(|comment| comment.version == wanted.2 && comment.id <= last);
                if review.last().map(|c| c.id) != Some(last) {
                    return Err(Refused::bad(
                        "Review the comments on this revision before sharing.",
                    ));
                }
            }
            Ok::<_, Refused>((shown, review))
        })
        .await?;
    let prepared = if matches!(share, Share::Create { .. } | Share::CreateWithComments { .. }) {
        let blobs = super::tool::blobs(commander);
        Some(
            tokio::task::spawn_blocking(move || page(&blobs, &shown, comments))
                .await
                .map_err(|_| RpcError::new(ErrorCode::Internal, "Could not scan the artifact."))??,
        )
    } else {
        None
    };
    let now = ftll_store::now();
    let mut entries = commander
        .shares
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    entries.retain(|_, slot| slot.expires > now);
    let full = || {
        RpcError::new(
            ErrorCode::Conflict,
            "Too many shares. Revoke an existing link first.",
        )
    };
    if !entries.contains_key(&key) {
        if entries.len() >= 512 {
            // Merely opening the panel must not exhaust share capacity. A retired generation
            // can be dropped safely because its replacement is random, never reset to zero.
            let oldest = entries
                .iter()
                .filter(|(_, slot)| slot.page.is_none())
                .min_by_key(|(_, slot)| slot.expires)
                .map(|(key, _)| key.clone());
            let Some(oldest) = oldest else { return Err(full()) };
            entries.remove(&oldest);
        }
        entries.insert(
            key.clone(),
            Slot {
                generation: random()?,
                changed_by: None,
                expires: now + DAY,
                page: None,
            },
        );
    }
    let used: usize = entries
        .values()
        .filter_map(|e| e.page.as_ref())
        .map(|p| p.body.len())
        .sum();
    let slot = entries.get_mut(&key).expect("inserted");
    match share {
        Share::Check => {}
        Share::Create { generation }
        | Share::CreateWithComments { generation, .. }
        | Share::Revoke { generation } => {
            if slot.changed_by.as_ref() != Some(&id) {
                if slot.generation != generation {
                    return Err(RpcError::new(
                        ErrorCode::Conflict,
                        "The link changed. Check its status again.",
                    ));
                }
                if slot.page.is_some() != prepared.is_some() {
                    if prepared.as_ref().is_some_and(|p| used + p.body.len() > MAX_BYTES) {
                        return Err(full());
                    }
                    slot.generation = random()?;
                    slot.changed_by = Some(id);
                    slot.expires = now + DAY;
                    slot.page = prepared;
                }
            }
        }
    }
    Ok(Reply::Artifact(wire::Reply::Share {
        generation: slot.generation.clone(),
        link: slot.page.as_ref().map(|p| format!("{base}{PREFIX}{}", p.token)),
        expires: slot.page.as_ref().map(|_| slot.expires),
        comments: slot.page.as_ref().map_or(0, |page| page.comments),
    }))
}

impl Shares {
    pub(crate) fn serve(&self, method: &Method, token: &str) -> Response<Full<Bytes>> {
        let mut response = Response::new(Full::new(Bytes::new()));
        let now = ftll_store::now();
        let mut entries = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        entries.retain(|_, slot| slot.expires > now);
        let page = entries
            .values()
            .filter_map(|slot| slot.page.as_ref())
            .find(|p| p.token == token);
        if method != Method::GET {
            *response.status_mut() = StatusCode::METHOD_NOT_ALLOWED;
        } else if let Some(page) = page {
            *response.body_mut() = Full::new(page.body.clone());
            response
                .headers_mut()
                .insert(header::CONTENT_TYPE, header::HeaderValue::from_static(page.mime));
        } else {
            *response.status_mut() = StatusCode::NOT_FOUND;
        }
        for (name, value) in [
            (header::CONTENT_SECURITY_POLICY, ftll_visual::page::CSP),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::CACHE_CONTROL, "no-store"),
        ] {
            response
                .headers_mut()
                .insert(name, header::HeaderValue::from_static(value));
        }
        response
    }
}
