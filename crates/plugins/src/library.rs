//! The plugins that are installed, whether they are on, and what they were allowed and told.

use crate::manifest::{valid_id, Manifest, Permissions};
use crate::{engine, Host, Running, Setup};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

/// Where a plugin came from, for those the user made themself.
pub const YOURS: &str = "yours";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub on: bool,
    /// What the user agreed to. A plugin that wants anything else waits until it is agreed to again.
    pub allowed: Option<Permissions>,
    pub settings: Map<String, Value>,
    pub from: String,
}

pub struct Library {
    root: PathBuf,
    file: PathBuf,
    states: BTreeMap<String, State>,
    /// Every plugin in the folder, or what is wrong with it.
    pub found: BTreeMap<String, Result<Manifest, String>>,
}

impl Library {
    /// `root` holds the plugins and what they store, `file` what the user decided about them.
    pub fn open(root: PathBuf, file: PathBuf) -> Library {
        let states = match std::fs::read_to_string(&file) {
            Ok(t) => serde_json::from_str(&t).unwrap_or_else(|_| {
                let _ = std::fs::copy(&file, file.with_extension("bad"));
                BTreeMap::new()
            }),
            Err(_) => BTreeMap::new(),
        };
        let mut l = Library { root, file, states, found: BTreeMap::new() };
        l.scan();
        l
    }

    pub fn scan(&mut self) {
        self.found.clear();
        for e in std::fs::read_dir(self.root.join("plugins")).into_iter().flatten().flatten() {
            let id = e.file_name().to_string_lossy().to_string();
            if !valid_id(&id) || !e.path().is_dir() {
                continue;
            }
            let m = Manifest::load(&e.path()).and_then(|m| if m.id == id { Ok(m) } else { Err(format!("plugin.toml: id is {:?} but the folder is {id:?}", m.id)) });
            self.found.insert(id, m);
        }
    }

    pub fn dir(&self, id: &str) -> PathBuf {
        self.root.join("plugins").join(id)
    }
    pub fn manifest(&self, id: &str) -> Option<&Manifest> {
        self.found.get(id)?.as_ref().ok()
    }
    pub fn name(&self, id: &str) -> String {
        self.manifest(id).map_or_else(|| id.to_string(), |m| m.name.clone())
    }
    pub fn state(&self, id: &str) -> State {
        self.states.get(id).cloned().unwrap_or_else(|| State { from: YOURS.into(), ..Default::default() })
    }
    fn change(&mut self, id: &str, f: impl FnOnce(&mut State)) -> Result<(), String> {
        let mut s = self.state(id);
        f(&mut s);
        self.states.insert(id.to_string(), s);
        self.save()
    }
    fn save(&self) -> Result<(), String> {
        let text = serde_json::to_string_pretty(&self.states).map_err(|e| e.to_string())?;
        crate::write_private(&self.file, text.as_bytes()).map_err(|e| format!("could not save {}: {e}", self.file.display()))
    }

    /// On, and allowed exactly what it asks for now.
    pub fn runs(&self, id: &str) -> bool {
        let s = self.state(id);
        s.on && self.manifest(id).is_some_and(|m| s.allowed.as_ref() == Some(&m.permissions))
    }
    /// On, but since then it has come to want something else.
    pub fn wants_more(&self, id: &str) -> bool {
        self.state(id).on && self.manifest(id).is_some() && !self.runs(id)
    }
    /// The user has read what it may do and turns it on.
    pub fn allow(&mut self, id: &str) -> Result<(), String> {
        let p = self.manifest(id).ok_or("there is no such plugin")?.permissions.clone();
        self.change(id, |s| {
            s.on = true;
            s.allowed = Some(p);
        })
    }
    pub fn turn_off(&mut self, id: &str) -> Result<(), String> {
        self.change(id, |s| s.on = false)
    }
    pub fn came_from(&mut self, id: &str, from: &str) -> Result<(), String> {
        self.change(id, |s| s.from = from.to_string())
    }
    pub fn set(&mut self, id: &str, key: &str, v: Value) -> Result<(), String> {
        let ok = self.manifest(id).and_then(|m| m.settings.iter().find(|s| s.key == key)).is_some_and(|s| s.fits(&v));
        if !ok {
            return Err(format!("{key} does not take this"));
        }
        self.change(id, |s| {
            s.settings.insert(key.to_string(), v);
        })
    }
    pub fn settings(&self, id: &str) -> Map<String, Value> {
        self.manifest(id).map(|m| engine::effective(m, &self.state(id).settings)).unwrap_or_default()
    }

    /// Off the bar and out of the folder, with what it stored. One the user made is only put aside.
    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        if !valid_id(id) {
            return Err("there is no such plugin".into());
        }
        let dir = self.dir(id);
        if self.state(id).from == YOURS {
            let aside = self.root.join("removed");
            std::fs::create_dir_all(&aside).map_err(|e| e.to_string())?;
            let to = (0..).map(|n| aside.join(if n == 0 { id.to_string() } else { format!("{id}-{n}") })).find(|p| !p.exists()).unwrap();
            std::fs::rename(&dir, to).map_err(|e| e.to_string())?;
        } else {
            std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        }
        let _ = std::fs::remove_file(self.data(id));
        let _ = std::fs::remove_file(self.data(id).with_extension("trust"));
        self.states.remove(id);
        self.found.remove(id);
        self.save()
    }

    fn data(&self, id: &str) -> PathBuf {
        self.root.join("data").join(format!("{id}.json"))
    }

    pub fn start(&self, id: &str, host: Arc<dyn Host>) -> Result<Running, String> {
        if !self.runs(id) {
            return Err("it is not on".into());
        }
        let m = self.manifest(id).ok_or("there is no such plugin")?.clone();
        let script = std::fs::read_to_string(self.dir(id).join("main.js")).map_err(|e| format!("main.js: {e}"))?;
        Ok(Running::start(Setup { manifest: m, script, settings: self.settings(id), data: self.data(id) }, host))
    }

    /// When its files last changed, to start it anew while it is being written.
    pub fn stamp(&self, id: &str) -> Option<SystemTime> {
        stamp(&self.dir(id))
    }
    pub fn stamps(&self) -> BTreeMap<String, SystemTime> {
        std::fs::read_dir(self.root.join("plugins")).into_iter().flatten().flatten().filter_map(|e| Some((e.file_name().to_string_lossy().to_string(), stamp(&e.path())?))).collect()
    }

    /// The beginnings of a new plugin, with the guide beside it for whoever, or whatever, writes it.
    pub fn sketch(&mut self, id: &str, name: &str, what: &str) -> Result<PathBuf, String> {
        if !valid_id(id) {
            return Err(format!("{id:?} must be small letters, digits and dashes"));
        }
        let dir = self.dir(id);
        if dir.exists() || self.states.contains_key(id) {
            return Err(format!("there is already a plugin {id}"));
        }
        let quoted = |s: &str| Value::String(s.chars().filter(|c| !c.is_control()).collect()).to_string();
        let short: String = what.chars().take(280).collect();
        let toml = format!(
            "id = \"{id}\"\nname = {}\nversion = \"0.1.0\"\napi = {}\nauthor = \"\"\ndescription = {}\nicon = \"puzzle\"\n\n[permissions]\n",
            quoted(name),
            crate::manifest::API,
            quoted(&short)
        );
        Manifest::parse(&toml)?;
        let js = "bar.show([{ icon: 'puzzle', text: 'Hello', click: () => bar.show([{ icon: 'party-popper', text: 'It works' }]) }]);\n";
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        for (f, t) in [("plugin.toml", toml.as_str()), ("main.js", js), ("AGENTS.md", crate::GUIDE), ("CLAUDE.md", "@AGENTS.md\n")] {
            std::fs::write(dir.join(f), t).map_err(|e| format!("{f}: {e}"))?;
        }
        self.scan();
        self.came_from(id, YOURS)?;
        Ok(dir)
    }
}

fn stamp(dir: &Path) -> Option<SystemTime> {
    ["plugin.toml", "main.js"].iter().filter_map(|f| std::fs::metadata(dir.join(f)).ok()?.modified().ok()).max()
}
