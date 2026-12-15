//! What an agent writes: a chart as data. Checked by [`Spec::check`] before anything draws it,
//! with errors that tell the agent what to change.

use serde::{Deserialize, Serialize};

/// The most series a bar, line or area chart colours: the palette's slots. Fold the rest into
/// one "Other" series.
pub const MAX_SERIES: usize = 4;
/// The most series a scatter colours: the slots that stay apart when any two can touch.
pub const MAX_SCATTER_SERIES: usize = 3;
/// The most categories on the x axis.
pub const MAX_CATEGORIES: usize = 120;
/// The most points in one series.
pub const MAX_POINTS: usize = 2_000;
/// The most characters in a name, a category or a label.
pub const MAX_LABEL: usize = 80;
/// The plot's height range, in points.
pub const HEIGHT: (f32, f32) = (140.0, 560.0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Magnitude by category: one bar per category and series, grouped or stacked.
    Bar,
    /// Change over an ordered x: a 2 pt line per series.
    Line,
    /// A line with its area filled to the baseline; stacked when `stacked`.
    Area,
    /// Two measures per point.
    Scatter,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Axis {
    /// What the axis measures, such as "Build time".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Written after every tick, such as "ms" or "%".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// The x axis's categories, in order. Bar charts need them; line and area charts use them
    /// unless their series give `points`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Series {
    pub name: String,
    /// One value per category (`null` for a gap).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<Option<f64>>,
    /// `[x, y]` pairs on a numeric x axis: scatter, or line and area without categories.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<[f64; 2]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Spec {
    pub kind: Kind,
    #[serde(default)]
    pub x: Axis,
    #[serde(default)]
    pub y: Axis,
    pub series: Vec<Series>,
    /// Bars and areas stack instead of standing side by side.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stacked: bool,
    /// The plot's height in points, without legend and axes. Default 220.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
}

impl Spec {
    /// `value` as a spec FTLL can draw, or what is wrong with it.
    pub fn checked(value: &serde_json::Value) -> Result<Spec, String> {
        let spec: Spec = serde_json::from_value(value.clone())
            .map_err(|e| format!("the chart's spec doesn't parse: {e}"))?;
        spec.check()?;
        Ok(spec)
    }

    /// About how tall `value` draws, in points, before it is checked: for a placeholder.
    pub fn deserialize_height(value: &serde_json::Value) -> f32 {
        let plot = value
            .get("height")
            .and_then(serde_json::Value::as_f64)
            .map_or(crate::layout::DEFAULT_HEIGHT, |h| h as f32)
            .clamp(HEIGHT.0, HEIGHT.1);
        plot + 2.0 * crate::layout::ROW + 40.0
    }

    /// Whether the x axis is categories (else numbers from `points`).
    pub fn categorical(&self) -> bool {
        match self.kind {
            Kind::Bar => true,
            Kind::Scatter => false,
            Kind::Line | Kind::Area => !self.x.categories.is_empty(),
        }
    }

    /// `Ok` when FTLL can draw this; otherwise what the agent should change.
    pub fn check(&self) -> Result<(), String> {
        let cap = match self.kind {
            Kind::Scatter => MAX_SCATTER_SERIES,
            _ => MAX_SERIES,
        };
        if self.series.is_empty() {
            return Err("`series` is empty: give at least one.".into());
        }
        if self.series.len() > cap {
            return Err(format!(
                "{} series is more than a {} chart can tell apart ({cap}). Fold the smallest into one \
                 series named \"Other\", or split the chart in two.",
                self.series.len(),
                kind_name(self.kind),
            ));
        }
        let long = |what: &str, s: &str| {
            (s.chars().count() > MAX_LABEL).then(|| {
                format!(
                    "{what} \"{}…\" is longer than {MAX_LABEL} characters.",
                    cut(s, 24)
                )
            })
        };
        for label in [&self.x.label, &self.x.unit, &self.y.label, &self.y.unit]
            .into_iter()
            .flatten()
        {
            if let Some(e) = long("The axis text", label) {
                return Err(e);
            }
        }
        if let Some(h) = self.height
            && !(HEIGHT.0..=HEIGHT.1).contains(&h)
        {
            return Err(format!(
                "`height` is {h}; give {} to {} points.",
                HEIGHT.0, HEIGHT.1
            ));
        }
        for axis in [&self.x, &self.y] {
            if let (Some(lo), Some(hi)) = (axis.min, axis.max)
                && lo.partial_cmp(&hi) != Some(std::cmp::Ordering::Less)
            {
                return Err(format!("An axis has `min` {lo} not below `max` {hi}."));
            }
        }
        if self.stacked && !matches!(self.kind, Kind::Bar | Kind::Area) {
            return Err("Only bar and area charts stack.".into());
        }
        let categorical = self.categorical();
        if categorical {
            let n = self.x.categories.len();
            if n == 0 {
                return Err("A bar chart needs `x.categories`, one per bar group.".into());
            }
            if n > MAX_CATEGORIES {
                return Err(format!(
                    "{n} categories is more than {MAX_CATEGORIES}; group them."
                ));
            }
            if let Some(e) = self.x.categories.iter().find_map(|c| long("The category", c)) {
                return Err(e);
            }
        }
        let mut any = false;
        for s in &self.series {
            if let Some(e) = long("The series name", &s.name) {
                return Err(e);
            }
            if categorical {
                if !s.points.is_empty() {
                    return Err(format!(
                        "Series \"{}\" gives `points` on a chart with categories: give `values`, one per category.",
                        s.name
                    ));
                }
                if s.values.len() != self.x.categories.len() {
                    return Err(format!(
                        "Series \"{}\" has {} values for {} categories: give one per category (null for none).",
                        s.name,
                        s.values.len(),
                        self.x.categories.len()
                    ));
                }
                any |= s.values.iter().flatten().next().is_some();
                if s.values.iter().flatten().any(|v| !v.is_finite()) {
                    return Err(format!(
                        "Series \"{}\" has a value that isn't a finite number.",
                        s.name
                    ));
                }
                if self.stacked && s.values.iter().flatten().any(|v| *v < 0.0) {
                    return Err(format!(
                        "Series \"{}\" has a negative value; stacks take only positives.",
                        s.name
                    ));
                }
            } else {
                if !s.values.is_empty() {
                    return Err(format!(
                        "Series \"{}\" gives `values` without `x.categories`: give `points` as [x, y] pairs, \
                         or add the categories.",
                        s.name
                    ));
                }
                if s.points.len() > MAX_POINTS {
                    return Err(format!(
                        "Series \"{}\" has {} points; the most is {MAX_POINTS}.",
                        s.name,
                        s.points.len()
                    ));
                }
                if s.points.iter().flatten().any(|v| !v.is_finite()) {
                    return Err(format!("Series \"{}\" has a point that isn't finite.", s.name));
                }
                any |= !s.points.is_empty();
            }
        }
        if !any {
            return Err("No series has a value to draw.".into());
        }
        if !categorical && self.stacked {
            return Err("A stacked area needs `x.categories` and `values`.".into());
        }
        Ok(())
    }
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Bar => "bar",
        Kind::Line => "line",
        Kind::Area => "area",
        Kind::Scatter => "scatter",
    }
}

fn cut(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}
