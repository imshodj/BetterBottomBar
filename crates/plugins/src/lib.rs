//! BetterBottomBar's plugins, the same on every system: what a plugin is (`manifest`), the sandbox it
//! runs in (`engine`), those that are installed (`library`) and where more come from (`market`).
//! The bar draws what they show and does what they ask, through `Host`.

mod channel;
pub mod check;
pub mod engine;
pub mod library;
pub mod manifest;
pub mod market;
pub mod node;
mod tls;

pub use engine::{Battery, Choice, Host, Output, Power, Running, Setup, Shown};
pub use library::Library;
pub use manifest::{Kind, Manifest, Permissions, Setting};
pub use node::{Button, Card, Entry, Panel, Part, Tone};

use std::path::Path;

/// Everything an author, or an author's AI, needs to know.
pub const GUIDE: &str = include_str!("../GUIDE.md");

/// Material Design icon names with their place in the Nerd Font, sorted by name.
static ICONS: &str = include_str!("icons.txt");

fn icons() -> &'static std::collections::HashMap<&'static str, char> {
    static MAP: std::sync::OnceLock<std::collections::HashMap<&'static str, char>> = std::sync::OnceLock::new();
    MAP.get_or_init(|| ICONS.lines().filter_map(|l| l.split_once(' ')).filter_map(|(n, c)| Some((n, char::from_u32(u32::from_str_radix(c, 16).ok()?)?))).collect())
}

/// The symbol of an icon; `mdi:lightbulb` as Home Assistant writes it will do.
pub fn icon(name: &str) -> Option<char> {
    icons().get(name.strip_prefix("mdi:").unwrap_or(name)).copied()
}

/// Every icon with this in its name.
pub fn icons_with(word: &str) -> impl Iterator<Item = &'static str> + '_ {
    ICONS.lines().filter_map(|l| l.split_once(' ')).map(|l| l.0).filter(move |n| n.contains(word))
}

/// Icons whose names have something in common with one that does not exist.
pub fn near(name: &str) -> String {
    let name = name.strip_prefix("mdi:").unwrap_or(name).to_lowercase();
    let words: Vec<&str> = name.split(['-', '_', ' ']).filter(|w| w.len() > 2).collect();
    let mut v: Vec<(usize, usize, &str)> = icons().keys().map(|k| (words.iter().filter(|w| k.contains(**w) || k.contains(w.get(..5).unwrap_or(w))).count(), k.len(), *k)).filter(|x| x.0 > 0).collect();
    v.sort_by_key(|x| (std::cmp::Reverse(x.0), x.1, x.2));
    if v.is_empty() {
        return String::new();
    }
    format!("; there are {}", v.iter().take(5).map(|x| x.2).collect::<Vec<_>>().join(", "))
}

/// Written whole or not at all, and readable by the user only: settings can hold tokens.
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = path.with_extension("tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o.open(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    #[test]
    fn icons_are_found_and_guessed() {
        assert_eq!(super::icon("mdi:lightbulb"), Some('\u{F0335}'));
        assert!(super::icon("nope").is_none());
        assert!(super::near("light-bulb-thing").contains("lightbulb") || super::near("light-bulb-thing").contains("light"));
    }
}
