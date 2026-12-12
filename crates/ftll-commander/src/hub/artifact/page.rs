//! An HTML artifact for eyes: a preview image, and a page in the system browser. Both reuse the
//! agents' visuals machinery (V1): the same sanitizer and Blitz render for the preview
//! ([`crate::visual::Visuals::render`], cached by content), and the same read-only page and policy
//! for the browser ([`ftll_visual::page::browser_page`], [`ftll_visual::page::CSP`]), served on the
//! commander's own port beside the visuals' pages.
//!
//! **Signed links.** A browser link names the project, slug, version, theme and expiry in its
//! path, with an HMAC-SHA-256 over them under a key this commander process made at random when it
//! first signed one. Nothing is stored per link: a link whose signature doesn't verify, or whose
//! expiry has passed, is refused with 403. A restart makes a new key, so older links stop.

use std::sync::{Arc, OnceLock};

use ftll_protocol::hub::artifact::{Kind, LINK_TTL};
use ftll_protocol::visual::{Reply as VisualReply, Source};
use ftll_protocol::{ErrorCode, Millis, ProjectId, Reply, RpcError};
use ftll_visual::Theme;
use http_body_util::Full;
use hyper::body::Bytes;
use hyper::{Method, Response, StatusCode, header};
use sha2::{Digest, Sha256};

use super::Refused;
use crate::server::Commander;

/// Where artifact pages are served, on the commander's port.
pub const PREFIX: &str = "/artifact/";

static KEY: OnceLock<[u8; 32]> = OnceLock::new();

fn key() -> &'static [u8; 32] {
    KEY.get_or_init(|| {
        let mut key = [0u8; 32];
        if getrandom::fill(&mut key).is_err() {
            // No randomness: links can't be made unguessable, so none verifies.
            key = [0; 32];
        }
        key
    })
}

fn hmac(message: &[u8]) -> [u8; 32] {
    let mut inner = [0x36u8; 64];
    let mut outer = [0x5cu8; 64];
    for (i, k) in key().iter().enumerate() {
        inner[i] ^= k;
        outer[i] ^= k;
    }
    let mut h = Sha256::new();
    h.update(inner);
    h.update(message);
    let first = h.finalize();
    let mut h = Sha256::new();
    h.update(outer);
    h.update(first);
    h.finalize().into()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok())
        .collect()
}

/// What a link opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub project: ProjectId,
    pub slug: String,
    pub version: u64,
    pub dark: bool,
    pub expires: Millis,
}

fn signed_part(link: &Link) -> String {
    format!(
        "{}/{}/{}/{}/{}",
        hex(link.project.as_str().as_bytes()),
        link.slug,
        link.version,
        if link.dark { "d" } else { "l" },
        link.expires
    )
}

/// The path of a link to `link`, signed.
pub fn sign(link: &Link) -> String {
    let part = signed_part(link);
    format!("{PREFIX}{part}/{}", hex(&hmac(part.as_bytes())))
}

/// Why a path opens nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Denied {
    /// Not an artifact link's shape.
    Shape,
    /// Its signature doesn't verify.
    Forged,
    Expired,
}

/// The link `path` names, once its signature verifies and it hasn't expired at `now`.
pub fn verify(path: &str, now: Millis) -> Result<Link, Denied> {
    let rest = path.strip_prefix(PREFIX).ok_or(Denied::Shape)?;
    let (part, signature) = rest.rsplit_once('/').ok_or(Denied::Shape)?;
    let signature = unhex(signature).ok_or(Denied::Shape)?;
    let expected = hmac(part.as_bytes());
    // Constant time: every byte is compared whatever the first difference.
    if signature.len() != expected.len()
        || signature
            .iter()
            .zip(expected.iter())
            .fold(0u8, |diff, (a, b)| diff | (a ^ b))
            != 0
    {
        return Err(Denied::Forged);
    }
    let fields: Vec<&str> = part.split('/').collect();
    let [project, slug, version, theme, expires] = fields.as_slice() else {
        return Err(Denied::Shape);
    };
    let link = Link {
        project: ProjectId(
            String::from_utf8(unhex(project).ok_or(Denied::Shape)?).map_err(|_| Denied::Shape)?,
        ),
        slug: (*slug).to_owned(),
        version: version.parse().map_err(|_| Denied::Shape)?,
        dark: *theme == "d",
        expires: expires.parse().map_err(|_| Denied::Shape)?,
    };
    if link.expires <= now {
        return Err(Denied::Expired);
    }
    Ok(link)
}

fn theme(dark: bool) -> Theme {
    if dark { Theme::Dark } else { Theme::Light }
}

/// An HTML version's title and source, read from the store.
async fn html(
    commander: &Arc<Commander>,
    project: ProjectId,
    slug: String,
    version: u64,
) -> Result<(String, String), Refused> {
    let shown = commander
        .read(move |core| super::version(core.conn(), &project, &slug, Some(version)))
        .await?;
    if shown.kind != Kind::Html {
        return Err(Refused::bad(format!(
            "Version {} is {}, not HTML.",
            shown.version,
            shown.kind.name()
        )));
    }
    let blobs = super::tool::blobs(commander);
    let title = shown.title.clone();
    let text = tokio::task::spawn_blocking(move || super::body_text(&blobs, &shown))
        .await
        .map_err(|error| Refused::new(ErrorCode::Internal, error.to_string()))??
        .unwrap_or_default();
    Ok((title, text))
}

/// `artifact.preview`: the version rendered as visuals are, cached by content.
pub async fn preview(
    commander: &Arc<Commander>,
    project: ProjectId,
    slug: String,
    version: u64,
    dark: bool,
    width: u32,
) -> Result<Reply, RpcError> {
    let (title, html) = html(commander, project, slug, version).await?;
    let source = Source::Html {
        title,
        html,
        height: None,
    };
    let rendered = commander
        .visuals()
        .render(&source, theme(dark), width)
        .await
        .map_err(|why| RpcError::new(ErrorCode::BadRequest, why))?;
    Ok(Reply::Visual(VisualReply::Rendered {
        blob: rendered.blob,
        width: rendered.width,
        height: rendered.height,
        scale: ftll_visual::render::SCALE,
        cut: rendered.cut,
    }))
}

/// Where a browser on this machine (or the LAN, or the tailnet) reaches the commander.
pub(super) fn base(commander: &Commander) -> Result<String, RpcError> {
    let endpoint = commander.trust().advertised().ok_or_else(|| {
        RpcError::new(
            ErrorCode::Unsupported,
            "this commander serves no pages: it isn't listening on a port",
        )
    })?;
    let host = if endpoint.host.contains(':') {
        format!("[{}]", endpoint.host)
    } else {
        endpoint.host.clone()
    };
    Ok(format!("http://{host}:{}", endpoint.port))
}

/// `artifact.open`: a signed link to the version as a page, working for [`LINK_TTL`].
pub async fn open(
    commander: &Arc<Commander>,
    project: ProjectId,
    slug: String,
    version: u64,
    dark: bool,
) -> Result<Reply, RpcError> {
    let base = base(commander)?;
    // It must be an HTML version that exists now, or the link would only ever fail.
    html(commander, project.clone(), slug.clone(), version).await?;
    let expires = ftll_store::now() + LINK_TTL;
    let link = Link {
        project,
        slug,
        version,
        dark,
        expires,
    };
    Ok(Reply::Visual(VisualReply::Link {
        url: format!("{base}{}", sign(&link)),
        expires,
    }))
}

fn plain(status: StatusCode, text: &'static str) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::from_static(text.as_bytes())));
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    response
}

/// `GET /artifact/...`: the page, read-only, under the visuals' policy that runs and loads
/// nothing; 403 for a link that is forged or expired.
pub async fn serve(commander: &Arc<Commander>, method: &Method, path: &str) -> Response<Full<Bytes>> {
    if method != Method::GET {
        return plain(StatusCode::METHOD_NOT_ALLOWED, "GET an artifact");
    }
    let link = match verify(path, ftll_store::now()) {
        Ok(link) => link,
        Err(Denied::Shape) => return plain(StatusCode::NOT_FOUND, "no such artifact page"),
        Err(Denied::Forged) => return plain(StatusCode::FORBIDDEN, "this link isn't valid"),
        Err(Denied::Expired) => {
            return plain(
                StatusCode::FORBIDDEN,
                "this link has expired; open it again from FTLL",
            );
        }
    };
    let (title, html) = match html(commander, link.project, link.slug, link.version).await {
        Ok(found) => found,
        Err(_) => return plain(StatusCode::NOT_FOUND, "no such artifact version"),
    };
    let dark = link.dark;
    let page = tokio::task::spawn_blocking(move || {
        ftll_visual::html_document(&html, theme(dark))
            .map(|doc| ftll_visual::page::browser_page(&title, &doc))
    })
    .await;
    let Ok(Ok(page)) = page else {
        return plain(StatusCode::UNPROCESSABLE_ENTITY, "this artifact can't be shown");
    };
    let mut response = Response::new(Full::new(Bytes::from(page)));
    let headers = response.headers_mut();
    let fixed = [
        (header::CONTENT_TYPE, "text/html; charset=utf-8"),
        (header::CONTENT_SECURITY_POLICY, ftll_visual::page::CSP),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::CACHE_CONTROL, "no-store"),
    ];
    for (name, value) in fixed {
        headers.insert(name, header::HeaderValue::from_static(value));
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_verifies_until_it_expires_and_a_changed_one_never() {
        let link = Link {
            project: ProjectId("p/1".into()),
            slug: "plan".into(),
            version: 2,
            dark: true,
            expires: 1_000,
        };
        let path = sign(&link);
        assert_eq!(verify(&path, 999), Ok(link.clone()));
        assert_eq!(verify(&path, 1_000), Err(Denied::Expired));
        // Another version, or a later expiry, under the same signature.
        let other = path.replace("/plan/2/", "/plan/1/");
        assert_eq!(verify(&other, 0), Err(Denied::Forged));
        let later = path.replace("/1000/", "/9999999/");
        assert_eq!(verify(&later, 0), Err(Denied::Forged));
        assert_eq!(verify("/artifact/x", 0), Err(Denied::Shape));
    }
}
