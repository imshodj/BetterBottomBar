//! `plugin.toml`: what a plugin is called, what it wants to be allowed, and what the user can set.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

/// The version of the interface plugins are written against.
pub const API: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub api: u32,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    /// A Material Design icon by name, as Home Assistant writes them (`lightbulb`).
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub permissions: Permissions,
    #[serde(default)]
    pub settings: Vec<Setting>,
}

/// Everything a plugin may do beyond drawing in its bubble. Nothing of it is allowed unless it is
/// written here and the user has agreed to it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Permissions {
    /// Hosts it may talk to: `api.example.com` (https only), `setting:url` for the address the user
    /// typed into that setting, or `*` for any.
    pub network: Vec<String>,
    /// Programs it may run, by name, or `*` for any.
    pub run: Vec<String>,
    /// Programs on this computer it may talk to: `discord`.
    pub channels: Vec<String>,
    /// Open web pages in the browser.
    pub open: bool,
    /// See which apps are installed and start them.
    pub apps: bool,
    /// Show notifications.
    pub notify: bool,
    /// Read battery levels.
    pub battery: bool,
    /// Read and switch the power profile.
    pub power: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Text,
    /// Kept apart from what is shown: never displayed again once typed.
    Secret,
    Url,
    Number,
    Switch,
    Choice,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setting {
    pub key: String,
    pub label: String,
    #[serde(default, rename = "type")]
    pub kind: Kind,
    #[serde(default)]
    pub default: Option<Value>,
    #[serde(default)]
    pub options: Vec<String>,
    /// An address (`url`) that is always talked to over https, whatever the user types before it.
    #[serde(default)]
    pub https: bool,
    /// A sentence shown where the value is typed.
    #[serde(default)]
    pub help: String,
}

impl Setting {
    pub fn start(&self) -> Value {
        self.default.clone().unwrap_or(match self.kind {
            Kind::Switch => Value::Bool(false),
            Kind::Number => Value::from(0),
            Kind::Choice => self.options.first().cloned().map_or(Value::Null, Value::String),
            _ => Value::String(String::new()),
        })
    }
    /// The value if it is of this setting's kind.
    pub fn fits(&self, v: &Value) -> bool {
        match self.kind {
            Kind::Switch => v.is_boolean(),
            Kind::Number => v.is_number(),
            Kind::Choice => v.as_str().is_some_and(|s| self.options.iter().any(|o| o == s)),
            _ => v.is_string(),
        }
    }
}

pub fn valid_id(s: &str) -> bool {
    (2..=40).contains(&s.len()) && s.starts_with(|c: char| c.is_ascii_lowercase()) && !s.ends_with('-') && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Manifest, String> {
        let m: Manifest = toml::from_str(text).map_err(|e| format!("plugin.toml: {}", e.to_string().trim()))?;
        m.check()?;
        Ok(m)
    }
    pub fn load(dir: &Path) -> Result<Manifest, String> {
        let text = std::fs::read_to_string(dir.join("plugin.toml")).map_err(|e| format!("plugin.toml: {e}"))?;
        Manifest::parse(&text)
    }

    fn check(&self) -> Result<(), String> {
        let bad = |s: String| Err(format!("plugin.toml: {s}"));
        if !valid_id(&self.id) {
            return bad(format!("id {:?} must be 2 to 40 small letters, digits and dashes, starting with a letter", self.id));
        }
        // It is shown where the user decides what to trust, so it has to be short and one line.
        if self.name.trim().is_empty() || self.name.chars().count() > 40 || self.name.chars().any(char::is_control) {
            return bad("name must be one line of 1 to 40 characters".into());
        }
        if self.description.chars().count() > 300 {
            return bad("description is longer than 300 characters".into());
        }
        if self.api == 0 || self.api > API {
            return bad(format!("api {} is not known here; this version has api {API}", self.api));
        }
        if self.version.is_empty() || !self.version.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())) {
            return bad("version must be numbers with dots, such as 1.0.0".into());
        }
        if !self.icon.is_empty() && crate::icon(&self.icon).is_none() {
            return bad(format!("there is no icon {:?}{}", self.icon, crate::near(&self.icon)));
        }
        let mut keys = std::collections::HashSet::new();
        for s in &self.settings {
            if s.key.is_empty() || !s.key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || !keys.insert(&s.key) {
                return bad(format!("setting key {:?} must be unique and made of letters, digits and _", s.key));
            }
            if s.kind == Kind::Choice && s.options.is_empty() {
                return bad(format!("setting {:?} is a choice without options", s.key));
            }
            if s.https && s.kind != Kind::Url {
                return bad(format!("setting {:?} has https but is not of type \"url\"", s.key));
            }
            if s.default.as_ref().is_some_and(|d| !s.fits(d)) {
                return bad(format!("the default of setting {:?} does not fit its type", s.key));
            }
        }
        for n in &self.permissions.network {
            if let Some(k) = n.strip_prefix("setting:") {
                if !self.settings.iter().any(|s| s.key == k && s.kind == Kind::Url) {
                    return bad(format!("network {n:?} needs a setting {k:?} of type \"url\""));
                }
            } else if n != "*" && (n.is_empty() || n.contains(['/', ':', '*', '@', ' '])) {
                return bad(format!("network {n:?} must be a host such as api.example.com, setting:KEY, or *"));
            }
        }
        for r in &self.permissions.run {
            if r != "*" && (r.is_empty() || r.contains(['/', ' '])) {
                return bad(format!("run {r:?} must be the name of a program, or *"));
            }
        }
        if let Some(c) = self.permissions.channels.iter().find(|c| *c != "discord") {
            return bad(format!("there is no channel {c:?}; known: discord"));
        }
        Ok(())
    }
}

impl Permissions {
    /// In plain words, for the user to agree to; the ones that deserve a second look come first.
    pub fn words(&self, settings: &[Setting]) -> Vec<(String, bool)> {
        let mut v = vec![];
        if self.run.iter().any(|r| r == "*") {
            v.push(("Run any program or command on this computer".to_string(), true));
        } else if !self.run.is_empty() {
            v.push((format!("Run these programs: {}", self.run.join(", ")), true));
        }
        if self.network.iter().any(|n| n == "*") {
            v.push(("Connect to any website".into(), true));
        } else {
            for n in &self.network {
                v.push(match n.strip_prefix("setting:") {
                    Some(k) => (format!("Connect to the address you set as “{}”", settings.iter().find(|s| s.key == k).map_or(k, |s| &s.label)), false),
                    None => (format!("Connect to {n}"), false),
                });
            }
        }
        for c in &self.channels {
            let c = if c == "discord" { "Discord" } else { c };
            v.push((format!("Talk to {c} on this computer"), false));
        }
        for (on, s) in [
            (self.apps, "See your installed apps and start them"),
            (self.open, "Open web pages in your browser"),
            (self.notify, "Show notifications"),
            (self.battery, "Read battery levels"),
            (self.power, "Read and switch the power profile"),
        ] {
            if on {
                v.push((s.into(), false));
            }
        }
        v
    }

    /// Those addresses only that the user typed.
    pub fn typed(&self) -> Permissions {
        Permissions { network: self.network.iter().filter(|n| n.starts_with("setting:")).cloned().collect(), ..Default::default() }
    }

    pub fn runs(&self, program: &str) -> bool {
        self.run.iter().any(|r| r == "*" || r == program)
    }

    /// The address as it will be asked for, if it is one the plugin may talk to.
    pub fn reaches(&self, address: &str, setting: impl Fn(&str) -> Option<String>) -> Result<url::Url, String> {
        let u = url::Url::parse(address).map_err(|e| format!("{address:?} is not an address: {e}"))?;
        if !matches!(u.scheme(), "http" | "https") || u.host_str().is_none() {
            return Err(format!("{address:?} is not an http or https address"));
        }
        for n in &self.network {
            let ok = match n.strip_prefix("setting:") {
                // The same scheme, host and port the user typed, so a token never leaves over http by itself.
                Some(k) => setting(k).and_then(|s| url::Url::parse(s.trim()).ok()).is_some_and(|s| s.origin() == u.origin()),
                None if n == "*" => true,
                None => u.scheme() == "https" && u.host_str().is_some_and(|h| h.eq_ignore_ascii_case(n)),
            };
            if ok {
                return Ok(u);
            }
        }
        Err(format!("not allowed to connect to {}: it is not in permissions.network", u.host_str().unwrap_or_default()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const BASE: &str = "id = \"x-1\"\nname = \"X\"\nversion = \"1.0.0\"\napi = 1\n";

    #[test]
    fn slips_are_told() {
        assert!(Manifest::parse(BASE).is_ok());
        for bad in [
            "icon = \"lihgtbulb\"",
            "[permissions]\nnetwrok = []",
            "[permissions]\nnetwork = [\"setting:url\"]",
            "[permissions]\nnetwork = [\"https://x.com/\"]",
            "[permissions]\nrun = [\"/bin/sh\"]",
            "[[settings]]\nkey = \"a\"\nlabel = \"A\"\ntype = \"number\"\ndefault = \"x\"",
        ] {
            assert!(Manifest::parse(&format!("{BASE}{bad}\n")).is_err(), "{bad}");
        }
        for id in ["../x", "X", "a", "a b", "-a", "a/b", "a."] {
            assert!(!valid_id(id), "{id}");
        }
    }

    #[test]
    fn only_what_was_allowed_is_reached() {
        let p = Permissions { network: vec!["api.example.com".into(), "setting:url".into()], ..Default::default() };
        let set = |k: &str| (k == "url").then(|| "http://ha.local:8123/".to_string());
        for ok in ["https://api.example.com/v1?x=1", "https://API.example.com/", "http://ha.local:8123/api/states"] {
            assert!(p.reaches(ok, set).is_ok(), "{ok}");
        }
        for no in [
            "http://api.example.com/",
            "https://api.example.com.evil.com/",
            "https://evil.com/api.example.com",
            "https://api.example.com@evil.com/",
            "http://ha.local/",
            "https://ha.local:8123/",
            "http://ha.local:8123@evil.com/",
            "http://127.0.0.1/",
            "file:///etc/passwd",
            "ftp://api.example.com/",
            "nonsense",
        ] {
            assert!(p.reaches(no, set).is_err(), "{no}");
        }
        assert!(p.reaches("http://ha.local:8123/", |_| None).is_err());
        assert!(!Permissions::default().runs("sh"));
    }
}
