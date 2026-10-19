//! Who is visiting, signed in or not: the ids every span, log, and error
//! carries so one visit can be followed across the browser, Web, and Argo.
//!
//! Two first-party cookies hold them. `anonymous_id` names the browser for a
//! year and becomes `enduser.pseudo.id`; `session_id` names one visit and
//! becomes `session.id`. A visit ends after thirty minutes without a request
//! or a day in all, and the next request starts a new one. Web and Argo issue
//! and refresh the same cookies, so whichever answers a browser first starts
//! the visit; `apps/web/src/lib/visitor.ts` implements this same contract.
//!
//! Only browsers get cookies: their requests carry `Sec-Fetch-Site`. Web's
//! server-side calls and the native app instead name the visit in W3C
//! `baggage`, so Argo's spans for them join the same visit; the native app
//! keeps the same ids and clock on the device. Webhooks and other callers
//! have no visitor.

use chrono::Utc;
use http::request::Parts;
use percent_encoding::percent_decode_str;
use uuid::Uuid;

use crate::shared::cookies::{self, Options, SameSite};

/// The cookie naming the browser.
pub const ANONYMOUS: &str = "anonymous_id";

/// The cookie naming the visit: `<id>.<started>`, its start in Unix seconds.
pub const SESSION: &str = "session_id";

/// How long the browser keeps its anonymous id.
const YEAR: u64 = 365 * 24 * 60 * 60;

/// A visit ends after this long without a request...
const IDLE: u64 = 30 * 60;

/// ...or this long after it started.
const LIFETIME: i64 = 24 * 60 * 60;

/// The visitor behind a request, and the cookies that keep its ids.
#[derive(Debug, Clone)]
pub struct Visitor {
    /// `enduser.pseudo.id`: the browser, across visits and sign-ins.
    pub anonymous: String,
    /// `session.id`: this visit.
    pub session: String,
    /// `session.previous_id`: the visit this request's visit replaced.
    pub previous: Option<String>,
    /// `Set-Cookie` values to send back; empty when the ids came from baggage.
    pub cookies: Vec<String>,
}

/// The request's visitor: a browser's ids from its cookies, starting any that
/// are missing or expired, or Web's or the native app's from `baggage`.
pub fn visit(parts: &Parts) -> Option<Visitor> {
    if !parts.headers.contains_key("sec-fetch-site") {
        return baggage(parts);
    }

    let secure = parts
        .headers
        .get("x-forwarded-proto")
        .is_some_and(|value| value == "https");
    let options = |max_age| Options {
        max_age,
        secure,
        same_site: SameSite::Lax,
    };
    let now = Utc::now().timestamp();

    // A browser keeps its anonymous id; a new one gets a cookie.
    let known = cookies::get(parts, ANONYMOUS).filter(|id| Uuid::parse_str(id).is_ok());
    let mut set = Vec::new();
    let anonymous = known.unwrap_or_else(|| {
        let id = Uuid::new_v4().to_string();
        set.push(cookies::set(ANONYMOUS, &id, options(YEAR)));
        id
    });

    // A visit continues until its cap; its cookie's idle clock restarts on
    // every request.
    let current = cookies::get(parts, SESSION).and_then(|value| session(&value));
    let (session, started, previous) = match current {
        Some((id, started)) if now - started < LIFETIME => (id, started, None),
        expired => (Uuid::new_v4().to_string(), now, expired.map(|(id, _)| id)),
    };
    set.push(cookies::set(
        SESSION,
        &format!("{session}.{started}"),
        options(IDLE),
    ));

    Some(Visitor {
        anonymous,
        session,
        previous,
        cookies: set,
    })
}

/// `<id>.<started>`, when both parts are well formed.
fn session(value: &str) -> Option<(String, i64)> {
    let (id, started) = value.split_once('.')?;
    Uuid::parse_str(id).ok()?;
    Some((id.to_owned(), started.parse().ok()?))
}

/// The visit Web names in `baggage` when it calls Argo while rendering, or the
/// native app on every request; the app also names the visit it replaced.
fn baggage(parts: &Parts) -> Option<Visitor> {
    let header = parts.headers.get("baggage")?.to_str().ok()?;
    let entry = |key: &str| {
        header
            .split(',')
            .filter_map(|member| member.split(';').next()?.split_once('='))
            .find(|(name, _)| name.trim() == key)
            .and_then(|(_, value)| percent_decode_str(value.trim()).decode_utf8().ok())
            .filter(|value| Uuid::parse_str(value).is_ok())
            .map(std::borrow::Cow::into_owned)
    };

    Some(Visitor {
        anonymous: entry("enduser.pseudo.id")?,
        session: entry("session.id")?,
        previous: entry("session.previous_id"),
        cookies: Vec::new(),
    })
}
