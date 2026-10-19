//! Reading request cookies and writing `Set-Cookie` values.
//!
//! Serialization follows AuthKit's `serializeCookie` attribute for attribute,
//! so a cookie Argo sets is the same bytes the web app's AuthKit middleware
//! would set.

use http::request::Parts;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};

/// Characters JavaScript's `encodeURIComponent` leaves as they are.
const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

/// The first cookie named `name`, percent-decoded.
pub fn get(parts: &Parts, name: &str) -> Option<String> {
    parts
        .headers
        .get_all(http::header::COOKIE)
        .iter()
        .filter_map(|header| header.to_str().ok())
        .flat_map(|header| header.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(key, _)| key.trim() == name)
        .and_then(|(_, value)| percent_decode_str(value.trim()).decode_utf8().ok())
        .map(std::borrow::Cow::into_owned)
}

/// Every cookie name on the request.
pub fn names(parts: &Parts) -> Vec<String> {
    parts
        .headers
        .get_all(http::header::COOKIE)
        .iter()
        .filter_map(|header| header.to_str().ok())
        .flat_map(|header| header.split(';'))
        .filter_map(|pair| {
            pair.trim()
                .split_once('=')
                .map(|(key, _)| key.trim().to_owned())
        })
        .collect()
}

#[derive(Clone, Copy)]
pub enum SameSite {
    Lax,
    None,
}

/// Attributes of a cookie, in the order AuthKit writes them.
#[derive(Clone, Copy)]
pub struct Options {
    pub max_age: u64,
    pub secure: bool,
    pub same_site: SameSite,
}

/// `name=value; Path=/; Max-Age=…; HttpOnly; Secure; SameSite=Lax`.
pub fn set(name: &str, value: &str, options: Options) -> String {
    serialize(name, value, options, options.max_age)
}

/// The `Set-Cookie` that deletes `name`: empty and already expired.
pub fn clear(name: &str, options: Options) -> String {
    serialize(name, "", options, 0)
}

fn serialize(name: &str, value: &str, options: Options, max_age: u64) -> String {
    let mut parts = vec![
        format!("{name}={}", utf8_percent_encode(value, COMPONENT)),
        "Path=/".to_owned(),
        format!("Max-Age={max_age}"),
        "HttpOnly".to_owned(),
    ];
    if options.secure {
        parts.push("Secure".to_owned());
    }
    parts.push(
        match options.same_site {
            SameSite::Lax => "SameSite=Lax",
            SameSite::None => "SameSite=None",
        }
        .to_owned(),
    );
    parts.join("; ")
}
