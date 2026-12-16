//! Fleet-wide usage of completed FTLL runs. Prices are dollars per million tokens.

use crate::TokenUsage;
use serde::{Deserialize, Serialize};

pub const PRICES: &str = "usage.prices";

/// Runs count on the date they finish, even when they started the day before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Day {
    /// YYYY-MM-DD in the Construct's time zone.
    pub date: String,
    pub input: u64,
    /// Includes reasoning, as in the output price.
    pub output: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Price {
    pub model: String,
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write: f64,
}

impl Price {
    pub fn valid(&self) -> bool {
        crate::settings::is_model(&self.model)
            && [self.input, self.output, self.cache_read, self.cache_write]
                .into_iter()
                .all(|n| (0.0..=1_000_000.0).contains(&n))
    }

    pub fn cost(&self, u: TokenUsage) -> f64 {
        (self.input * u.input as f64
            + self.output * (u.output as f64 + u.reasoning as f64)
            + self.cache_read * u.cache_read as f64
            + self.cache_write * u.cache_write as f64)
            / 1_000_000.0
    }
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Spending {
    /// None when OpenCode chose its own default and did not name it.
    pub model: Option<String>,
    pub runs: u64,
    pub usage: TokenUsage,
    pub cost: f64,
    pub custom: bool,
}

impl Spending {
    pub fn apply(&mut self, prices: &[Price]) {
        let price = prices.iter().find(|p| Some(&p.model) == self.model.as_ref());
        self.custom = price.is_some();
        self.cost = price.map_or(self.usage.cost, |p| p.cost(self.usage));
    }
}
