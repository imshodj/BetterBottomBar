//! What a plugin draws: a short row of parts, as it hands them over.

use serde::{Deserialize, Serialize};

/// How a part is coloured. Plugins name a meaning, not a colour, so every theme suits them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    #[default]
    Normal,
    Dim,
    Accent,
    Good,
    Warn,
    Bad,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Part {
    pub id: String,
    /// A Material Design icon, by name.
    pub icon: String,
    /// An installed app, by id: its own icon instead.
    pub app: String,
    pub text: String,
    /// The widest text expected here, so the bubble does not twitch as numbers change.
    pub like: String,
    /// Smaller words after the text.
    pub note: String,
    pub tone: Tone,
    /// Lit like a switch that is on.
    pub on: bool,
    /// A ring around the icon, 0 to 1.
    pub ring: Option<f32>,
    /// A small line chart, each value 0 to 1.
    pub chart: Vec<f32>,
    /// Its name in the menu.
    pub title: String,
    /// Set by the sandbox from the functions that were given.
    pub clicks: bool,
    pub scrolls: bool,
    pub menu: Vec<Entry>,
}

/// A line in the menu of a part, or of the whole plugin.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    pub label: String,
    pub checked: Option<bool>,
    /// Without, it is only something to read.
    pub clicks: bool,
}

const PARTS: usize = 24;
const LINES: usize = 14;

fn cut(s: &mut String, n: usize) {
    if s.contains(|c: char| c.is_control()) {
        *s = s.replace(|c: char| c.is_control(), " ");
    }
    if s.chars().count() > n {
        *s = s.chars().take(n - 1).collect::<String>() + "…";
    }
}

/// Kept to what a bar has room for, whatever the plugin asked for.
pub fn tidy(parts: &mut Vec<Part>, menu: &mut Vec<Entry>) {
    parts.truncate(PARTS);
    for p in parts {
        cut(&mut p.text, 60);
        cut(&mut p.like, 60);
        cut(&mut p.note, 40);
        cut(&mut p.title, 40);
        p.ring = p.ring.filter(|r| r.is_finite()).map(|r| r.clamp(0.0, 1.0));
        p.chart.truncate(120);
        p.chart.retain(|v| v.is_finite());
        lines(&mut p.menu);
    }
    lines(menu);
}
fn lines(v: &mut Vec<Entry>) {
    v.truncate(LINES);
    for e in v {
        cut(&mut e.label, 48);
    }
}
