//! Admission and settlement share one lock. A permit holder checks the latest headers
//! just before sending, including limits received while it waited for a slot.

use std::collections::{HashMap, VecDeque};
use std::time::UNIX_EPOCH;

use reqwest::header::HeaderMap;
use serde_json::Value;

use super::{Budget, Error, Millis};

pub(super) const HOUR: Millis = 3_600_000;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Class {
    Interactive,
    Action,
    Watch,
    Sync,
    Prefetch,
}

impl Class {
    // These bound traffic, including free conditional reads. Only GitHub can say
    // how much quota that traffic spent.
    fn cap(self) -> usize {
        match self {
            Self::Interactive => 5_000,
            Self::Action => 2_000,
            Self::Watch => 1_500,
            Self::Sync => 750,
            Self::Prefetch => 250,
        }
    }

    fn floor(self) -> u64 {
        match self {
            Self::Interactive => 0,
            Self::Action => 10,
            Self::Watch => 12,
            Self::Sync => 15,
            Self::Prefetch => 25,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Resource {
    Core,
    Graphql,
    Search,
}

#[derive(Clone, Copy)]
struct Quota {
    remaining: u64,
    limit: u64,
    reset: Millis,
}

impl Quota {
    fn at_most(self, percent: u64) -> bool {
        u128::from(self.remaining) * 100 <= u128::from(self.limit) * u128::from(percent)
    }
}

#[derive(Default)]
struct Usage {
    calls: HashMap<Class, VecDeque<Millis>>,
    hits: VecDeque<Millis>,
    quota: Option<Quota>,
}

fn prune(times: &mut VecDeque<Millis>, now: Millis) {
    while times.front().is_some_and(|t| *t <= now - HOUR) {
        times.pop_front();
    }
}

#[derive(Default)]
pub(super) struct Policy {
    resources: HashMap<Resource, Usage>,
    last: Option<Resource>,
    generation: u64,
    strikes: u32,
    until: Millis,
    hard_until: Millis,
}

impl Policy {
    pub(super) fn budget(&self, authenticated: bool, now: Millis) -> Budget {
        let quota = self.last.and_then(|r| self.resources.get(&r)?.quota);
        Budget {
            remaining: quota.map(|q| q.remaining),
            limit: quota.map(|q| q.limit),
            reset: quota.map(|q| q.reset),
            waiting_until: (self.until > now).then_some(self.until),
            strikes: self.strikes,
            authenticated,
        }
    }

    fn quota(&self, resource: Resource, now: Millis) -> Option<Quota> {
        self.resources.get(&resource)?.quota.filter(|q| q.reset > now)
    }

    pub(super) fn scale(&self, resource: Resource, now: Millis) -> Millis {
        match self.quota(resource, now) {
            Some(q) if u128::from(q.remaining) * 4 < u128::from(q.limit) => 4,
            Some(q) if q.at_most(50) => 2,
            _ => 1,
        }
    }

    pub(super) fn admit(
        &mut self,
        resource: Resource,
        class: Class,
        now: Millis,
        jitter: Millis,
    ) -> Result<u64, Error> {
        let until = if class == Class::Interactive {
            self.hard_until
        } else if self.until != 0 {
            self.until.saturating_add(jitter)
        } else {
            0
        };
        if until > now {
            return Err(Error::Limited { until });
        }
        if let Some(q) = self.quota(resource, now)
            && q.at_most(class.floor())
        {
            return Err(Error::Limited { until: q.reset });
        }
        let calls = self
            .resources
            .entry(resource)
            .or_default()
            .calls
            .entry(class)
            .or_default();
        prune(calls, now);
        if calls.len() >= class.cap() {
            return Err(Error::Limited {
                until: calls[0] + HOUR,
            });
        }
        calls.push_back(now);
        Ok(self.generation)
    }

    pub(super) fn observe(&mut self, resource: Resource, headers: &HeaderMap, status: u16, now: Millis) {
        let resource = match text(headers, "x-ratelimit-resource") {
            Some("graphql") => Resource::Graphql,
            Some("core") => Resource::Core,
            Some("search") => Resource::Search,
            None => resource,
            _ => return,
        };
        let usage = self.resources.entry(resource).or_default();
        if status == 304 {
            prune(&mut usage.hits, now);
            usage.hits.push_back(now);
        }
        let (Some(remaining), Some(limit), Some(reset)) = (
            number(headers, "x-ratelimit-remaining"),
            number(headers, "x-ratelimit-limit"),
            reset(headers),
        ) else {
            return;
        };
        if limit == 0
            || reset <= now
            || usage
                .quota
                .is_some_and(|old| reset < old.reset || (reset == old.reset && remaining > old.remaining))
        {
            return;
        }
        usage.quota = Some(Quota {
            remaining,
            limit,
            reset,
        });
        self.last = Some(resource);
    }

    pub(super) fn settle(
        &mut self,
        generation: u64,
        status: u16,
        headers: &HeaderMap,
        bytes: &[u8],
        json: Option<&Value>,
        now: Millis,
    ) -> Result<(), Error> {
        let exhausted = number(headers, "x-ratelimit-remaining") == Some(0);
        let errors = json.and_then(|v| v["errors"].as_array());
        let limited = status == 429
            || (status == 403
                && (exhausted || {
                    let message =
                        String::from_utf8_lossy(&bytes[..bytes.len().min(16 * 1024)]).to_ascii_lowercase();
                    message.contains("rate limit") || message.contains("abuse")
                }))
            || errors.is_some_and(|list| {
                list.iter().any(|e| {
                    exhausted
                        || e["type"] == "RATE_LIMITED"
                        || e["extensions"]["code"] == "RATE_LIMITED"
                        || e["message"]
                            .as_str()
                            .is_some_and(|s| s.to_ascii_lowercase().contains("rate limit"))
                })
            });
        if !limited {
            if ((200..300).contains(&status) || status == 304)
                && errors.is_none()
                && generation == self.generation
            {
                self.strikes = 0;
                self.until = 0;
                self.hard_until = 0;
            }
            return Ok(());
        }

        let retry = retry_after(headers, now);
        let backoff = (30_000_i64 << self.strikes.min(5)).min(900_000);
        let until = retry
            .or_else(|| reset(headers).filter(|at| *at > now))
            .unwrap_or_else(|| now.saturating_add(backoff));
        self.until = self.until.max(until);
        if retry.is_some() || status == 429 {
            self.hard_until = self.hard_until.max(until);
        }
        self.strikes = self.strikes.saturating_add(1);
        self.generation = self.generation.wrapping_add(1);
        Err(Error::Limited { until: self.until })
    }
}

fn text<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    Some(headers.get(name)?.to_str().ok()?.trim())
}

fn number(headers: &HeaderMap, name: &str) -> Option<u64> {
    text(headers, name)?.parse().ok()
}

fn reset(headers: &HeaderMap) -> Option<Millis> {
    Millis::try_from(number(headers, "x-ratelimit-reset")?)
        .ok()?
        .checked_mul(1000)
}

fn retry_after(headers: &HeaderMap, now: Millis) -> Option<Millis> {
    let value = text(headers, "retry-after")?;
    if let Ok(seconds) = value.parse::<u64>() {
        return Some(
            now.saturating_add(
                Millis::try_from(seconds)
                    .unwrap_or(Millis::MAX)
                    .saturating_mul(1000),
            ),
        );
    }
    let time = httpdate::parse_http_date(value)
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?;
    Millis::try_from(time.as_millis()).ok().filter(|at| *at > now)
}
