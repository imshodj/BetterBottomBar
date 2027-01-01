//! Trying a plugin without a bar: it runs for a few seconds and everything it does is written down.
//! Nothing it asks for happens, apart from requests over the network.

use crate::{engine, Battery, Choice, Host, Manifest, Output, Panel, Part, Power, Running, Setup, Shown};
use serde_json::{Map, Value};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Default)]
struct Paper {
    lines: Mutex<Vec<String>>,
    shown: Mutex<Shown>,
    wrong: Mutex<Vec<String>>,
}
impl Paper {
    fn say(&self, s: String) {
        self.lines.lock().unwrap().push(s);
    }
}
fn words(p: &Part) -> String {
    let mut v = vec![];
    if !p.icon.is_empty() {
        v.push(format!("({})", p.icon));
    }
    v.extend([&p.text, &p.note].into_iter().filter(|s| !s.is_empty()).cloned());
    if let Some(r) = p.ring {
        v.push(format!("ring {:.0}%", r * 100.0));
    }
    if !p.chart.is_empty() {
        v.push(format!("chart of {}", p.chart.len()));
    }
    for (on, s) in [(p.on, "on"), (p.clicks, "clicks"), (p.scrolls, "scrolls"), (!p.menu.is_empty(), "menu")] {
        if on {
            v.push(format!("<{s}>"));
        }
    }
    format!("[{}: {}]", p.id, v.join(" "))
}
impl Host for Paper {
    fn show(&self, _: &str, s: Shown) {
        self.say(format!("shows    {}", if s.parts.is_empty() { "nothing".into() } else { s.parts.iter().map(words).collect::<Vec<_>>().join(" ") }));
        *self.shown.lock().unwrap() = s;
    }
    fn problem(&self, _: &str, t: Option<String>) {
        if let Some(t) = t {
            self.wrong.lock().unwrap().push(t);
        }
    }
    fn log(&self, _: &str, t: &str) {
        self.say(format!("log      {}", t.trim_end().replace('\n', "\n         ")));
    }
    fn open(&self, u: &str) {
        self.say(format!("opens    {u}"));
    }
    fn notify(&self, _: &str, a: &str, b: &str) {
        self.say(format!("notifies {a}: {b}"));
    }
    fn apps(&self) -> Vec<Choice> {
        ["Files", "Browser"].iter().map(|s| Choice { id: s.to_lowercase(), label: s.to_string(), on: false }).collect()
    }
    fn launch(&self, a: &str) {
        self.say(format!("launches {a}"));
    }
    fn run(&self, p: &str, a: &[String]) -> Result<Output, String> {
        self.say(format!("runs     {p} {a:?} (not really)"));
        Ok(Output::default())
    }
    fn start(&self, p: &str, a: &[String]) -> Result<(), String> {
        self.say(format!("starts   {p} {a:?} (not really)"));
        Ok(())
    }
    fn ask(&self, _: &str, t: &str, _: &str, _: bool) -> Option<String> {
        self.say(format!("asks     {t} (answered with nothing)"));
        None
    }
    fn pick(&self, _: &str, t: &str, o: &[Choice], _: bool) -> Option<Vec<String>> {
        self.say(format!("asks     {t}: {} choices (answered with nothing)", o.len()));
        None
    }
    fn setup(&self, _: &str, s: &crate::Setting, _: &Value) -> bool {
        self.say(format!("asks     for the setting {} (answered with nothing)", s.key));
        false
    }
    fn confirm(&self, _: &str, t: &str) -> bool {
        self.say(format!("asks     {} (answered with no)", t.lines().next().unwrap_or_default()));
        false
    }
    fn panel(&self, _: &str, _: i64, first: bool, p: Option<Panel>) {
        self.say(match p {
            Some(p) => format!(
                "panel    {}{}: {}",
                if first { "opens: " } else { "" },
                [p.title, p.note].join(" ").trim(),
                p.cards.iter().map(|c| format!("[{}: {}{}]", c.id, [c.label.as_str(), c.note.as_str()].join(" ").trim(), if c.clicks { " <clicks>" } else { "" })).collect::<Vec<_>>().join(" ")
            ),
            None => "panel    closes".into(),
        });
    }
    fn picture(&self, _: &str, name: &str, b: &[u8]) -> Result<(), String> {
        self.say(format!("picture  {name}: {} kB", b.len() / 1000));
        Ok(())
    }
    fn batteries(&self) -> Vec<Battery> {
        vec![Battery { name: "Test Mouse".into(), level: 0.4, charging: false, kind: "mouse".into(), online: true }]
    }
    fn power(&self) -> Result<Power, String> {
        Ok(Power { now: "balanced".into(), profiles: ["performance", "balanced", "power-saver"].map(String::from).to_vec() })
    }
    fn set_power(&self, p: &str) -> Result<(), String> {
        self.say(format!("switches power to {p} (not really)"));
        Ok(())
    }
}

/// What a plugin in this folder does in `seconds`, then on a click on each of its parts.
/// The second value says whether all went well.
pub fn check(dir: &Path, set: &Map<String, Value>, seconds: f64) -> (String, bool) {
    let m = match Manifest::load(dir) {
        Ok(m) => m,
        Err(e) => return (format!("{e}\n"), false),
    };
    let script = match std::fs::read_to_string(dir.join("main.js")) {
        Ok(s) => s,
        Err(e) => return (format!("main.js: {e}\n"), false),
    };
    let mut out = format!("{} {}\n", m.name, m.version);
    for (w, _) in m.permissions.words(&m.settings) {
        out += &format!("may      {w}\n");
    }
    let (paper, data) = (Arc::new(Paper::default()), std::env::temp_dir().join(format!("bbb-check-{}-{}.json", m.id, std::process::id())));
    let r = Running::start(Setup { settings: engine::effective(&m, set), manifest: m, script, data: data.clone() }, paper.clone());
    std::thread::sleep(Duration::from_secs_f64(seconds.clamp(0.2, 120.0)));
    let parts = paper.shown.lock().unwrap().parts.clone();
    for p in parts.iter().filter(|p| p.clicks) {
        paper.say(format!("— click on {}", p.id));
        r.click(&p.id);
        std::thread::sleep(Duration::from_millis(400));
    }
    drop(r);
    let _ = std::fs::remove_file(data.with_extension("trust"));
    let _ = std::fs::remove_file(data);
    out += &paper.lines.lock().unwrap().join("\n");
    let wrong = paper.wrong.lock().unwrap();
    out += &if wrong.is_empty() { "\nno problems\n".to_string() } else { format!("\n{} problem(s); the last: {}\n", wrong.len(), wrong.last().unwrap()) };
    (out, wrong.is_empty())
}
