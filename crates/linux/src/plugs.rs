//! Plugins on Linux: what they may ask of the desktop, and the ones on the bar now.

use crate::desk;
use crate::sources::Msg;
use crate::theme::Part;
use bbb_plugins::market::{self, Offer};
use bbb_plugins::{Battery, Choice, Host, Kind, Library, Output, Panel, Power, Running, Setting, Shown};
use serde_json::Value;
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

pub enum Note {
    Shown(String, Shown),
    Problem(String, Option<String>),
    Set(String, String, Value),
    Launch(String),
    Offers(Vec<Offer>, Vec<String>),
    Got(Box<Offer>, Result<Vec<(String, Vec<u8>)>, String>),
    /// A new plugin was asked for: its id, its name and what it should do.
    Make(String, String, String),
    /// A picture chosen for the start button.
    Logo(String),
    /// A colour chosen for a part of the custom theme.
    Colour(Part, String),
    /// A plugin's panel: its number, whether it is to open, and what is on it.
    Panel(String, i64, bool, Option<Panel>),
    Picture(String, String, tiny_skia::Pixmap),
    /// Apps to put on the bar, and to take off it.
    Pins(Vec<String>, Vec<String>),
    /// Apps were installed or removed.
    Apps,
    /// Files of plugins changed.
    Changed,
}

struct Desk {
    tx: Sender<Msg>,
    apps: Vec<Choice>,
}

/// Dialogs show what plugins wrote; Qt would take tags in it for formatting, even fetch pictures.
fn plain(s: &str) -> String {
    s.replace('<', "‹").replace('>', "›")
}

/// Plasma's own dialogs. `None` if it was dismissed.
fn dialog(args: &[&str]) -> Option<String> {
    let out = crate::desk::command("kdialog").args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim_end_matches('\n').to_string())
}
/// Plasma's icon chooser, or its file dialog. The answer comes back as `Note::Logo`.
pub fn pick_logo(tx: Sender<Msg>, file: bool) {
    std::thread::spawn(move || {
        let home = desk::home();
        let start = Some(home.join("Pictures")).filter(|p| p.is_dir()).unwrap_or(home);
        let got = match file {
            true => dialog(&["--title", "Logo", "--getopenfilename", &start.to_string_lossy(), "Pictures (*.svg *.png *.jpg *.jpeg *.webp)"]),
            false => dialog(&["--title", "Logo", "--geticon"]),
        };
        if let Some(l) = got.map(|l| l.trim().to_string()).filter(|l| !l.is_empty()) {
            let _ = tx.send(Msg::Plugin(Note::Logo(l)));
        }
    });
}
/// Plasma's colour dialog. The answer comes back as `Note::Colour`.
pub fn pick_colour(tx: Sender<Msg>, part: Part, now: String) {
    std::thread::spawn(move || {
        if let Some(c) = dialog(&["--title", part.name(), "--getcolor", "--default", &now]) {
            let _ = tx.send(Msg::Plugin(Note::Colour(part, c)));
        }
    });
}
fn choose(title: &str, text: &str, options: &[Choice], many: bool) -> Option<Vec<String>> {
    let (from, title) = (plain(title), plain(text));
    // Numbers for names: what a plugin calls its choices never reaches the dialog's own options.
    let labels: Vec<(String, String)> = options.iter().enumerate().map(|(n, o)| (n.to_string(), plain(&o.label))).collect();
    let mut a = vec!["--title", from.as_str(), "--geometry", "560x640"];
    if many {
        a.extend(["--separate-output", "--checklist", title.as_str(), "--"]);
    } else {
        a.extend(["--menu", title.as_str(), "--"]);
    }
    for ((n, l), o) in labels.iter().zip(options) {
        a.extend([n.as_str(), l.as_str()]);
        if many {
            a.push(if o.on { "on" } else { "off" });
        }
    }
    let out = dialog(&a)?;
    Some(out.lines().filter_map(|l| options.get(l.trim().parse::<usize>().ok()?)).map(|o| o.id.clone()).collect())
}

/// Which apps are pinned, out of all there are; those that are now are marked. The answer comes back as `Note::Pins`.
pub fn pick_apps(tx: Sender<Msg>, all: Vec<Choice>) {
    std::thread::spawn(move || {
        let Some(got) = choose("Apps on the bar", "Tick the apps to keep on the bar. Others are there while they are open.", &all, true) else { return };
        let (on, off): (Vec<_>, Vec<_>) = all.into_iter().filter(|c| c.on != got.contains(&c.id)).partition(|c| !c.on);
        let ids = |v: Vec<Choice>| v.into_iter().map(|c| c.id).collect();
        let _ = tx.send(Msg::Plugin(Note::Pins(ids(on), ids(off))));
    });
}
pub fn sorry(text: String) {
    std::thread::spawn(move || dialog(&["--title", "BetterBottomBar", "--sorry", &plain(&text)]));
}
pub fn ask(title: &str, text: &str, value: &str, secret: bool) -> Option<String> {
    let (title, text) = (plain(title), plain(text));
    if secret {
        dialog(&["--title", &title, "--password", &text])
    } else {
        dialog(&["--title", &title, "--geometry", "460x140", "--inputbox", &text, "--", value])
    }
}
/// Asks for a setting; the value if it is one this setting takes.
fn ask_setting(name: &str, s: &Setting, now: &Value) -> Option<Value> {
    let text = if s.help.is_empty() { s.label.clone() } else { format!("{}\n\n{}", s.label, s.help) };
    let was = now.as_str().map(str::to_string).unwrap_or_else(|| if now.is_null() { String::new() } else { now.to_string() });
    let v = ask(name, &text, &was, s.kind == Kind::Secret)?;
    match s.kind {
        Kind::Number => serde_json::Number::from_f64(v.trim().replace(',', ".").parse().ok()?).map(Value::Number),
        _ => Some(Value::String(v)),
    }
}

impl Host for Desk {
    fn show(&self, id: &str, s: Shown) {
        let _ = self.tx.send(Msg::Plugin(Note::Shown(id.into(), s)));
    }
    fn problem(&self, id: &str, t: Option<String>) {
        let _ = self.tx.send(Msg::Plugin(Note::Problem(id.into(), t)));
    }
    fn log(&self, id: &str, t: &str) {
        eprintln!("betterbottombar: plugin {id}: {t}");
    }
    fn open(&self, u: &str) {
        desk::run_app(&["xdg-open", u]);
    }
    fn notify(&self, from: &str, title: &str, text: &str) {
        let (from, title, text) = (from.to_string(), title.to_string(), text.replace('&', "&amp;").replace('<', "&lt;"));
        std::thread::spawn(move || {
            let Ok(c) = zbus::blocking::Connection::session() else { return };
            let hints: HashMap<&str, zbus::zvariant::Value> = HashMap::new();
            let _ = c.call_method(
                Some("org.freedesktop.Notifications"),
                "/org/freedesktop/Notifications",
                Some("org.freedesktop.Notifications"),
                "Notify",
                &(from.as_str(), 0u32, "preferences-plugin", title.as_str(), text.as_str(), Vec::<&str>::new(), hints, -1i32),
            );
        });
    }
    fn apps(&self) -> Vec<Choice> {
        self.apps.clone()
    }
    fn launch(&self, app: &str) {
        let _ = self.tx.send(Msg::Plugin(Note::Launch(app.into())));
    }
    fn run(&self, program: &str, args: &[String]) -> Result<Output, String> {
        let mut c = crate::desk::command(program).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("{program}: {e}"))?;
        let read = |r: Option<Box<dyn Read + Send>>| {
            std::thread::spawn(move || {
                let mut b = vec![];
                if let Some(mut r) = r {
                    // The rest is read too, or the program would wait for someone to take it.
                    let _ = r.by_ref().take(1 << 20).read_to_end(&mut b);
                    let _ = std::io::copy(&mut r, &mut std::io::sink());
                }
                String::from_utf8_lossy(&b).into_owned()
            })
        };
        let (out, err) = (read(c.stdout.take().map(|s| Box::new(s) as _)), read(c.stderr.take().map(|s| Box::new(s) as _)));
        let until = std::time::Instant::now() + Duration::from_secs(20);
        let status = loop {
            match c.try_wait() {
                Ok(Some(s)) => break s,
                Ok(None) if std::time::Instant::now() < until => std::thread::sleep(Duration::from_millis(15)),
                _ => {
                    let _ = (c.kill(), c.wait());
                    return Err(format!("{program} took longer than 20 seconds; bar.start is for programs that stay"));
                }
            }
        };
        Ok(Output { code: status.code().unwrap_or(-1), out: out.join().unwrap_or_default(), err: err.join().unwrap_or_default() })
    }
    fn start(&self, program: &str, args: &[String]) -> Result<(), String> {
        let mut v = vec![program];
        v.extend(args.iter().map(String::as_str));
        desk::run_app(&v).then_some(()).ok_or_else(|| format!("could not start {program}"))
    }
    fn ask(&self, from: &str, title: &str, value: &str, secret: bool) -> Option<String> {
        ask(&format!("{from} (plugin)"), title, value, secret)
    }
    fn pick(&self, from: &str, title: &str, options: &[Choice], many: bool) -> Option<Vec<String>> {
        choose(&format!("{from} (plugin)"), title, options, many)
    }
    fn setup(&self, id: &str, s: &Setting, now: &Value) -> bool {
        let Some(v) = ask_setting(id, s, now) else { return false };
        let good = v.as_str() != Some("");
        let _ = self.tx.send(Msg::Plugin(Note::Set(id.into(), s.key.clone(), v)));
        good
    }
    fn confirm(&self, from: &str, text: &str) -> bool {
        dialog(&["--title", &plain(&format!("{from} (plugin)")), "--yes-label", "Trust it", "--no-label", "Do not trust", "--warningyesno", &plain(text)]).is_some()
    }
    fn panel(&self, id: &str, n: i64, first: bool, p: Option<Panel>) {
        let _ = self.tx.send(Msg::Plugin(Note::Panel(id.into(), n, first, p)));
    }
    fn picture(&self, id: &str, name: &str, bytes: &[u8]) -> Result<(), String> {
        let _ = self.tx.send(Msg::Plugin(Note::Picture(id.into(), name.into(), crate::panel::decode(bytes)?)));
        Ok(())
    }
    fn batteries(&self) -> Vec<Battery> {
        batteries()
    }
    fn power(&self) -> Result<Power, String> {
        let p = profiles()?;
        let all: Vec<HashMap<String, zbus::zvariant::OwnedValue>> = p.get_property("Profiles").map_err(|e| e.to_string())?;
        let mut names: Vec<String> = all.iter().filter_map(|m| String::try_from(m.get("Profile")?.clone()).ok()).collect();
        // The daemon starts with the weakest; people expect the strongest first.
        names.reverse();
        Ok(Power { now: p.get_property("ActiveProfile").map_err(|e| e.to_string())?, profiles: names })
    }
    fn set_power(&self, to: &str) -> Result<(), String> {
        profiles()?.set_property("ActiveProfile", to).map_err(|e| e.to_string())
    }
}

fn profiles() -> Result<zbus::blocking::Proxy<'static>, String> {
    let c = zbus::blocking::Connection::system().map_err(|e| e.to_string())?;
    let mut why = String::new();
    for (name, path) in [("org.freedesktop.UPower.PowerProfiles", "/org/freedesktop/UPower/PowerProfiles"), ("net.hadess.PowerProfiles", "/net/hadess/PowerProfiles")] {
        match zbus::blocking::Proxy::new(&c, name, path, name).and_then(|p| p.get_property::<String>("ActiveProfile").map(|_| p)) {
            Ok(p) => return Ok(p),
            Err(e) => why = e.to_string(),
        }
    }
    Err(format!("this system has no power profiles ({why})"))
}

/// What the kernel knows, which includes wireless mice whose battery UPower leaves out while they
/// sleep; then what only UPower knows, such as Bluetooth headsets.
pub fn batteries() -> Vec<Battery> {
    let mut v: Vec<Battery> = vec![];
    let mut known = vec![];
    for e in std::fs::read_dir("/sys/class/power_supply").into_iter().flatten().flatten() {
        let d = e.path();
        let read = |f: &str| std::fs::read_to_string(d.join(f)).map(|s| s.trim().to_string()).unwrap_or_default();
        if read("type") != "Battery" {
            continue;
        }
        known.push(e.file_name().to_string_lossy().to_string());
        let level = read("capacity").parse::<f32>().ok().or(match read("capacity_level").as_str() {
            "Full" => Some(100.0),
            "High" => Some(80.0),
            "Normal" => Some(50.0),
            "Low" => Some(15.0),
            "Critical" => Some(5.0),
            _ => None,
        });
        let Some(level) = level else { continue };
        let device = read("scope") == "Device";
        let name = [read("manufacturer"), read("model_name")].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" ");
        v.push(Battery {
            kind: if device { kind(&d, &name) } else { "system" }.into(),
            name: if !device || name.is_empty() {
                if device {
                    "Device".into()
                } else {
                    "Battery".into()
                }
            } else {
                name
            },
            level: (level / 100.0).clamp(0.0, 1.0),
            charging: read("status") == "Charging",
            online: read("online") != "0",
        });
    }
    if let Some(more) = upower(&known) {
        v.extend(more);
    }
    v.sort_by(|a, b| (a.kind != "system", &a.name).cmp(&(b.kind != "system", &b.name)));
    v
}

fn kind(d: &std::path::Path, name: &str) -> &'static str {
    let n = name.to_lowercase();
    let has = |w: &[&str]| w.iter().any(|w| n.contains(w));
    if has(&["headset", "headphone", "earbuds", "buds"]) {
        return "headset";
    }
    if has(&["controller", "gamepad", "dualsense", "dualshock", "xbox"]) {
        return "gamepad";
    }
    if has(&["keyboard", "keys"]) {
        return "keyboard";
    }
    // Mice have a node of that name below their input device.
    let nodes = std::fs::read_dir(d.join("device/input")).into_iter().flatten().flatten().flat_map(|i| std::fs::read_dir(i.path()).into_iter().flatten().flatten());
    let mut names = nodes.map(|n| n.file_name().to_string_lossy().to_string());
    if has(&["mouse"]) || names.any(|n| n.starts_with("mouse")) {
        "mouse"
    } else {
        "device"
    }
}

fn upower(known: &[String]) -> Option<Vec<Battery>> {
    let c = zbus::blocking::Connection::system().ok()?;
    let p = zbus::blocking::Proxy::new(&c, "org.freedesktop.UPower", "/org/freedesktop/UPower", "org.freedesktop.UPower").ok()?;
    let paths: Vec<zbus::zvariant::OwnedObjectPath> = p.call("EnumerateDevices", &()).ok()?;
    let mut v = vec![];
    for path in paths {
        let Ok(d) = zbus::blocking::Proxy::new(&c, "org.freedesktop.UPower", path, "org.freedesktop.UPower.Device") else { continue };
        let native: String = d.get_property("NativePath").unwrap_or_default();
        let kind = d.get_property::<u32>("Type").unwrap_or(0);
        // 1 is the mains; batteries of the computer itself came from the kernel.
        if kind == 1 || kind == 2 || known.iter().any(|k| native.ends_with(k.as_str())) || !d.get_property("IsPresent").unwrap_or(true) {
            continue;
        }
        let kind = match kind {
            5 => "mouse",
            6 => "keyboard",
            12 => "gamepad",
            17..=19 => "headset",
            _ => "device",
        };
        let level: f64 = d.get_property("Percentage").unwrap_or(0.0);
        v.push(Battery {
            name: d.get_property("Model").unwrap_or_else(|_| "Device".into()),
            level: (level / 100.0) as f32,
            charging: d.get_property::<u32>("State").unwrap_or(0) == 1,
            kind: kind.into(),
            online: true,
        });
    }
    Some(v)
}

/// The plugins of this bar.
pub struct Plugs {
    pub lib: Library,
    running: HashMap<String, Running>,
    pub shown: HashMap<String, Shown>,
    pub problems: HashMap<String, String>,
    host: Arc<dyn Host>,
    tx: Sender<Msg>,
    pub offers: Vec<Offer>,
    /// What the marketplace is doing, or what went wrong there.
    pub word: String,
    stamps: BTreeMap<String, SystemTime>,
    pub loading: bool,
}

impl Plugs {
    pub fn new(tx: Sender<Msg>, apps: &desk::Apps) -> Plugs {
        let mut list: Vec<Choice> = apps.all.values().filter(|a| !a.hidden && !a.name.is_empty()).map(|a| Choice { id: a.id.clone(), label: a.name.clone(), on: false }).collect();
        list.sort_by_key(|c| c.label.to_lowercase());
        let lib = Library::open(desk::data_home().join("betterbottombar"), desk::own_dir().join("plugins.json"));
        let stamps = lib.stamps();
        let mut p = Plugs {
            lib,
            running: HashMap::new(),
            shown: HashMap::new(),
            problems: HashMap::new(),
            host: Arc::new(Desk { tx: tx.clone(), apps: list }),
            tx,
            offers: market::shipped(),
            word: String::new(),
            stamps,
            loading: false,
        };
        let ids: Vec<String> = p.lib.found.keys().cloned().collect();
        for id in ids {
            p.sync(&id);
        }
        p
    }

    /// Runs if it should, ends if it should not.
    pub fn sync(&mut self, id: &str) {
        self.running.remove(id);
        self.shown.remove(id);
        self.problems.remove(id);
        if let Some(Err(e)) = self.lib.found.get(id) {
            self.problems.insert(id.into(), e.clone());
        }
        if self.lib.wants_more(id) {
            self.problems.insert(id.into(), "It was changed and wants other permissions.".into());
        }
        if self.lib.runs(id) {
            match self.lib.start(id, self.host.clone()) {
                Ok(r) => {
                    self.running.insert(id.into(), r);
                }
                Err(e) => {
                    self.problems.insert(id.into(), e);
                }
            }
        }
    }

    /// Whether it takes any room on the bar.
    pub fn visible(&self, id: &str) -> bool {
        self.lib.state(id).on && (self.shown.get(id).is_some_and(|s| !s.parts.is_empty()) || self.problems.contains_key(id))
    }
    pub fn part(&self, id: &str, part: &str) -> Option<&bbb_plugins::Part> {
        self.shown.get(id)?.parts.iter().find(|p| p.id == part)
    }
    pub fn click(&self, id: &str, part: &str) {
        if let Some(r) = self.running.get(id) {
            r.click(part);
        }
    }
    pub fn scroll(&self, id: &str, part: &str, by: i32) {
        if let Some(r) = self.running.get(id) {
            r.scroll(part, by);
        }
    }
    pub fn running(&self, id: &str) -> bool {
        self.running.contains_key(id)
    }
    pub fn panel(&self, id: &str, n: i64, what: &str) {
        if let Some(r) = self.running.get(id) {
            r.panel(n, what);
        }
    }
    pub fn menu(&self, id: &str, entry: &str) {
        if let Some(r) = self.running.get(id) {
            r.menu(entry);
        }
    }
    pub fn set(&mut self, id: &str, key: &str, v: Value) {
        if let Err(e) = self.lib.set(id, key, v) {
            eprintln!("betterbottombar: plugin {id}: {e}");
        }
        if let Some(r) = self.running.get(id) {
            r.settings(self.lib.settings(id));
        }
    }

    /// Asks for a setting from the menu.
    pub fn ask(&self, id: &str, key: &str) {
        let Some(s) = self.lib.manifest(id).and_then(|m| m.settings.iter().find(|s| s.key == key)).cloned() else { return };
        let now = if s.kind == Kind::Secret { Value::Null } else { self.lib.settings(id).get(key).cloned().unwrap_or(Value::Null) };
        let (tx, id, name) = (self.tx.clone(), id.to_string(), self.lib.name(id));
        std::thread::spawn(move || {
            if let Some(v) = ask_setting(&name, &s, &now) {
                let _ = tx.send(Msg::Plugin(Note::Set(id, s.key, v)));
            }
        });
    }

    /// Reads the lists of others; what ships with the bar is there without.
    pub fn look(&mut self, lists: &[String]) {
        if self.loading || lists.is_empty() {
            return;
        }
        self.loading = true;
        let (tx, lists) = (self.tx.clone(), lists.to_vec());
        std::thread::spawn(move || {
            let (o, w) = market::offers(&lists);
            let _ = tx.send(Msg::Plugin(Note::Offers(o, w)));
        });
    }
    pub fn get(&mut self, id: &str) {
        let Some(o) = self.offers.iter().find(|o| o.manifest.id == id).cloned() else { return };
        self.word = format!("Getting {}…", o.manifest.name);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let r = market::download(&o);
            let _ = tx.send(Msg::Plugin(Note::Got(Box::new(o), r)));
        });
    }

    /// Plugins whose files changed since the last look. Only those get started again.
    pub fn changed(&mut self) -> Vec<String> {
        let now = self.lib.stamps();
        let ids: std::collections::BTreeSet<String> =
            now.iter().filter(|(k, t)| self.stamps.get(*k) != Some(t)).map(|(k, _)| k.clone()).chain(self.stamps.keys().filter(|k| !now.contains_key(*k)).cloned()).collect();
        self.stamps = now;
        if !ids.is_empty() {
            self.lib.scan();
            for id in &ids {
                self.sync(id);
            }
        }
        ids.into_iter().collect()
    }

    /// Asks what a new plugin should do. The answer comes back as `Note::Make`.
    pub fn wish(&self) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let title = "Make a plugin with AI";
            let Some(what) = ask(title, "What should it do? For example: show the price of Bitcoin, and turn red when it falls more than 5% in a day.", "", false).filter(|s| !s.trim().is_empty())
            else {
                return;
            };
            let Some(name) = ask(title, "What is it called?", "", false).filter(|s| !s.trim().is_empty()) else { return };
            let name: String = name.trim().chars().take(40).collect();
            let mut id: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
            id = id.split('-').filter(|s| !s.is_empty()).collect::<Vec<_>>().join("-");
            if !id.starts_with(|c: char| c.is_ascii_lowercase()) || id.len() < 2 {
                id = format!("my-{id}");
            }
            id.truncate(38);
            let _ = tx.send(Msg::Plugin(Note::Make(id.trim_end_matches('-').to_string(), name, what)));
        });
    }
    /// A folder with the beginnings of it, and an AI at work there if there is one on this computer.
    pub fn make(&mut self, id: &str, name: &str, what: &str) -> Result<(), String> {
        let id = &(1..).map(|n| if n == 1 { id.to_string() } else { format!("{id}-{n}") }).find(|i| !self.lib.dir(i).exists() && self.lib.state(i).allowed.is_none()).unwrap();
        let dir = self.lib.sketch(id, name, what)?;
        self.stamps = self.lib.stamps();
        let d = dir.to_string_lossy().to_string();
        let prompt = format!("Write the BetterBottomBar plugin in this folder. AGENTS.md is the complete guide; read it first. It should do this: {what}\n\nWhen it is written, run `betterbottombar plugin check .` until it reports no problems.");
        for ai in ["claude", "codex", "gemini"] {
            if desk::has(ai) && desk::has("konsole") {
                return desk::run_app(&["konsole", "--workdir", &d, "-e", ai, &prompt]).then_some(()).ok_or("could not open a terminal".into());
            }
        }
        desk::run_app(&["xdg-open", &d]);
        Ok(())
    }
}

/// Wakes the bar when apps are installed or removed, which it is told of once things are quiet again.
pub fn watch_apps(tx: Sender<Msg>) {
    let dirs: Vec<_> = desk::data_dirs().iter().map(|d| d.join("applications")).collect();
    std::thread::Builder::new()
        .name("apps".into())
        .spawn(move || {
            use std::os::unix::ffi::OsStrExt;
            let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
            if fd < 0 {
                return;
            }
            loop {
                for d in dirs.iter().cloned().chain(dirs.iter().flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()))) {
                    if let Ok(c) = std::ffi::CString::new(d.as_os_str().as_bytes()) {
                        unsafe { libc::inotify_add_watch(fd, c.as_ptr(), libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_CREATE | libc::IN_DELETE | libc::IN_MOVED_FROM) };
                    }
                }
                let mut buf = [0u8; 8192];
                if unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) } <= 0 {
                    return;
                }
                // An update of the system writes many.
                let mut quiet = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
                while unsafe { libc::poll(&mut quiet, 1, 1200) } > 0 {
                    if unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) } <= 0 {
                        return;
                    }
                }
                if tx.send(Msg::Plugin(Note::Apps)).is_err() {
                    return;
                }
            }
        })
        .ok();
}

/// Wakes the bar when plugins change on disk, while they are being written for example.
pub fn watch(tx: Sender<Msg>) {
    let root = desk::data_home().join("betterbottombar/plugins");
    let _ = std::fs::create_dir_all(&root);
    std::thread::Builder::new()
        .name("plugin files".into())
        .spawn(move || {
            use std::os::unix::ffi::OsStrExt;
            let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
            if fd < 0 {
                return;
            }
            loop {
                // Folders come and go, so all are named again each time; one already watched stays as it is.
                for d in std::iter::once(root.clone()).chain(std::fs::read_dir(&root).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir())) {
                    if let Ok(c) = std::ffi::CString::new(d.as_os_str().as_bytes()) {
                        unsafe { libc::inotify_add_watch(fd, c.as_ptr(), libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_CREATE | libc::IN_DELETE | libc::IN_MOVED_FROM) };
                    }
                }
                let mut buf = [0u8; 8192];
                if unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) } <= 0 {
                    return;
                }
                // An editor or an AI writes several files at once.
                std::thread::sleep(Duration::from_millis(250));
                if tx.send(Msg::Plugin(Note::Changed)).is_err() {
                    return;
                }
            }
        })
        .ok();
}
