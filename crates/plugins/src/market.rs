//! Where plugins come from: those that ship with the bar, and lists others publish.
//!
//! A list is an `index.json` with each plugin's `plugin.toml` as JSON and the SHA-256 of its files;
//! the files lie beside it in `ID/`. Nothing is unpacked and nothing is run while installing.

use crate::library::{Library, YOURS};
use crate::manifest::Manifest;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;

pub const BUILT_IN: &str = "built-in";
const FILE: u64 = 1 << 20;
const FILES: usize = 32;

macro_rules! built_in {
    ($($id:literal),+ $(,)?) => {
        &[$(($id, &[
            ("plugin.toml", include_str!(concat!("../../../plugins/", $id, "/plugin.toml"))),
            ("main.js", include_str!(concat!("../../../plugins/", $id, "/main.js"))),
        ])),+]
    };
}
#[allow(clippy::type_complexity)]
static SHIPPED: &[(&str, &[(&str, &str)])] = built_in!("home-assistant", "discord", "shortcuts", "batteries", "power-profile", "weather", "unifi-protect");

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Offer {
    pub manifest: Manifest,
    /// Name and SHA-256 of each file.
    pub files: BTreeMap<String, String>,
    #[serde(skip)]
    pub from: String,
}

#[derive(Default, Serialize, Deserialize)]
struct Index {
    plugins: Vec<serde_json::Value>,
}

fn sum(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}
fn plain(name: &str) -> bool {
    (1..=64).contains(&name.len()) && !name.starts_with('.') && name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

/// What ships with the bar.
pub fn shipped() -> Vec<Offer> {
    SHIPPED
        .iter()
        .filter_map(|(_, files)| {
            let manifest = Manifest::parse(files[0].1).ok()?;
            Some(Offer { manifest, files: files.iter().map(|(n, t)| (n.to_string(), sum(t.as_bytes()))).collect(), from: BUILT_IN.into() })
        })
        .collect()
}

/// Lists travel over https; a plain address is only for one's own computer.
fn trusted(address: &str) -> Result<url::Url, String> {
    let u = url::Url::parse(address).map_err(|e| format!("{address}: {e}"))?;
    match (u.scheme(), u.host_str()) {
        ("https", Some(_)) | ("http", Some("localhost" | "127.0.0.1")) => Ok(u),
        _ => Err(format!("{address}: a list of plugins needs an https address")),
    }
}
fn get(u: &url::Url, most: u64) -> Result<Vec<u8>, String> {
    let r = crate::engine::agent(Default::default()).get(u.as_str()).call().map_err(|e| format!("{u}: {e}"))?;
    if r.status().as_u16() != 200 {
        return Err(format!("{u}: answered {}", r.status().as_u16()));
    }
    r.into_body().into_with_config().limit(most).read_to_vec().map_err(|e| format!("{u}: {e}"))
}

/// Everything on offer, and what could not be read. What ships with the bar comes first and keeps its
/// name: a list cannot offer something else under it.
pub fn offers(lists: &[String]) -> (Vec<Offer>, Vec<String>) {
    let (mut all, mut wrong) = (shipped(), vec![]);
    for l in lists {
        match trusted(l).and_then(|u| get(&u, 4 << 20)).and_then(|b| serde_json::from_slice::<Index>(&b).map_err(|e| format!("{l}: {e}"))) {
            Err(e) => wrong.push(e),
            Ok(i) => {
                for v in i.plugins {
                    // One that is broken, or made for a later version, does not take the rest with it.
                    let Ok(mut o) = serde_json::from_value::<Offer>(v) else { continue };
                    let again = toml::to_string(&o.manifest).ok().and_then(|t| Manifest::parse(&t).ok());
                    if again.is_some() && !all.iter().any(|a| a.manifest.id == o.manifest.id) {
                        o.from = l.clone();
                        all.push(o);
                    }
                }
            }
        }
    }
    (all, wrong)
}

/// Whether version `a` is later than `b`.
pub fn newer(a: &str, b: &str) -> bool {
    let n = |s: &str| s.split('.').map(|p| p.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    let (mut a, mut b) = (n(a), n(b));
    let len = a.len().max(b.len());
    a.resize(len, 0);
    b.resize(len, 0);
    a > b
}

/// The files of an offer, each checked against the list.
pub fn download(o: &Offer) -> Result<Vec<(String, Vec<u8>)>, String> {
    if o.files.len() > FILES || o.files.keys().any(|f| !plain(f)) || !o.files.contains_key("main.js") {
        return Err("the list has something wrong with this plugin".into());
    }
    let mut out = vec![];
    for (name, want) in &o.files {
        let bytes = if o.from == BUILT_IN {
            let files = SHIPPED.iter().find(|s| s.0 == o.manifest.id).ok_or("not shipped")?.1;
            files.iter().find(|f| f.0 == name).ok_or("not shipped")?.1.as_bytes().to_vec()
        } else {
            let u = trusted(&o.from)?.join(&format!("{}/{name}", o.manifest.id)).map_err(|e| e.to_string())?;
            get(&u, FILE)?
        };
        if !sum(&bytes).eq_ignore_ascii_case(want) {
            return Err(format!("{name} is not the file the list describes"));
        }
        out.push((name.clone(), bytes));
    }
    // What the user was shown has to be what they get.
    let toml = out.iter().find(|f| f.0 == "plugin.toml").ok_or("the list leaves out plugin.toml")?;
    if Manifest::parse(&String::from_utf8_lossy(&toml.1))? != o.manifest {
        return Err("plugin.toml is not what the list says".into());
    }
    Ok(out)
}

/// Into the library, replacing an older one from the same place. It stays off until it is allowed.
pub fn install(lib: &mut Library, o: &Offer, files: &[(String, Vec<u8>)]) -> Result<(), String> {
    let id = &o.manifest.id;
    let to = lib.dir(id);
    if to.exists() {
        let from = lib.state(id).from;
        if from != o.from {
            return Err(if from == YOURS { format!("you have a plugin of your own called {id}") } else { format!("{id} is already here, from {from}") });
        }
    }
    let new = to.with_file_name(format!(".{id}.new"));
    let old = to.with_file_name(format!(".{id}.old"));
    let io = |e: std::io::Error| format!("could not install: {e}");
    let _ = (std::fs::remove_dir_all(&new), std::fs::remove_dir_all(&old));
    std::fs::create_dir_all(&new).map_err(io)?;
    for (n, b) in files {
        std::fs::write(new.join(n), b).map_err(io)?;
    }
    if to.exists() {
        std::fs::rename(&to, &old).map_err(io)?;
    }
    std::fs::rename(&new, &to).map_err(io)?;
    let _ = std::fs::remove_dir_all(&old);
    lib.scan();
    lib.came_from(id, &o.from)
}

/// An `index.json` for a folder of plugins, to publish as a list.
pub fn index(dir: &Path) -> Result<String, String> {
    let mut plugins = vec![];
    let mut dirs: Vec<_> = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?.flatten().map(|e| e.path()).filter(|p| p.join("plugin.toml").is_file()).collect();
    dirs.sort();
    for d in dirs {
        let manifest = Manifest::load(&d).map_err(|e| format!("{}: {e}", d.display()))?;
        if d.file_name().and_then(|n| n.to_str()) != Some(&manifest.id) {
            return Err(format!("{}: the folder must be called {}", d.display(), manifest.id));
        }
        let mut files = BTreeMap::new();
        for f in ["plugin.toml", "main.js"] {
            files.insert(f.to_string(), sum(&std::fs::read(d.join(f)).map_err(|e| format!("{}/{f}: {e}", d.display()))?));
        }
        plugins.push(serde_json::to_value(Offer { manifest, files, from: String::new() }).map_err(|e| e.to_string())?);
    }
    serde_json::to_string_pretty(&Index { plugins }).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_numbers() {
        assert!(newer("1.10.0", "1.9.3") && newer("2", "1.9") && !newer("1.0", "1.0.0") && !newer("1.0.0", "1.0.1"));
    }

    #[test]
    fn all_that_ships_is_sound() {
        assert_eq!(shipped().len(), SHIPPED.len());
        for (s, o) in SHIPPED.iter().zip(shipped()) {
            assert_eq!(s.0, o.manifest.id);
            download(&o).unwrap();
        }
    }

    #[test]
    fn files_that_differ_are_refused() {
        let mut o = shipped().remove(0);
        o.files.insert("main.js".into(), "00".into());
        assert!(download(&o).is_err());
        let mut o = shipped().remove(0);
        o.files.insert("../evil".into(), "00".into());
        assert!(download(&o).is_err());
        let mut o = shipped().remove(0);
        o.manifest.permissions = Default::default();
        assert!(download(&o).unwrap_err().contains("not what the list says"));
        assert!(trusted("http://example.com/index.json").is_err() && trusted("file:///etc/passwd").is_err());
    }

    #[test]
    fn installing_and_removing() {
        let root = std::env::temp_dir().join(format!("bbb-lib-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let open = || Library::open(root.clone(), root.join("plugins.json"));
        let mut l = open();
        let o = shipped().remove(0);
        let id = o.manifest.id.clone();
        let files = download(&o).unwrap();
        install(&mut l, &o, &files).unwrap();
        assert!(!l.runs(&id), "it waits to be allowed");
        l.allow(&id).unwrap();
        assert!(open().runs(&id), "and that is remembered");
        // A version that wants more has to be allowed again.
        let toml = std::fs::read_to_string(l.dir(&id).join("plugin.toml")).unwrap();
        std::fs::write(l.dir(&id).join("plugin.toml"), toml.replace("[permissions]", "[permissions]\nrun = [\"*\"]")).unwrap();
        l.scan();
        assert!(!l.runs(&id) && l.wants_more(&id));
        let mut other = o.clone();
        other.from = "https://elsewhere.example/index.json".into();
        assert!(install(&mut l, &other, &files).is_err(), "nobody else can replace it");
        l.remove(&id).unwrap();
        assert!(!l.dir(&id).exists() && open().found.is_empty());
        // One's own is put aside, never deleted.
        l.sketch("my-thing", "My \"thing\"", "does\nthings").unwrap();
        assert!(l.manifest("my-thing").is_some());
        l.remove("my-thing").unwrap();
        assert!(root.join("removed/my-thing/main.js").is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(root.join("plugins.json")).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}
