//! One plugin running: a JavaScript engine on a thread of its own, with nothing in it but `bar`.
//! Whatever it asks for passes `Inside::call`, which checks the permissions before the host acts.

use crate::manifest::{Kind, Manifest};
use crate::node::{tidy, Entry, Panel, Part};
use crate::tls::{origin, Own, Pins};
use rquickjs::allocator::{Allocator, RustAllocator};
use rquickjs::{CatchResultExt, Context, Function, Persistent, Runtime};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long a plugin may work without a pause before it is ended.
const TURN: Duration = Duration::from_millis(1500);
const LATE: &str = "stopped: it worked for more than 1.5 seconds without a pause";
const MEMORY: usize = 64 << 20;
const BODY: u64 = 8 << 20;
const STORE: usize = 1 << 20;
/// Requests, programs and dialogs under way at once.
const BUSY: usize = 12;
/// How an error starts that `bar.trust` may help with.
const CERTIFICATE: &str = "certificate: ";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    pub parts: Vec<Part>,
    pub menu: Vec<Entry>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Battery {
    pub name: String,
    /// 0 to 1.
    pub level: f32,
    pub charging: bool,
    /// `system`, `mouse`, `keyboard`, `headset`, `gamepad` or `device`.
    pub kind: String,
    /// Whether it is in use now; a wireless device that sleeps still has its last level.
    pub online: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Power {
    pub now: String,
    pub profiles: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    pub id: String,
    pub label: String,
    pub on: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Output {
    pub code: i32,
    pub out: String,
    pub err: String,
}

/// What the program around the plugins does for them. Permissions have been checked by then.
/// `ask`, `pick`, `confirm`, `picture`, `run`, `apps`, `batteries` and `power` may take their time: they are called on a thread of their own.
pub trait Host: Send + Sync + 'static {
    fn show(&self, plugin: &str, shown: Shown);
    /// Something went wrong, or no longer is.
    fn problem(&self, plugin: &str, text: Option<String>);
    fn log(&self, plugin: &str, text: &str);
    fn open(&self, url: &str);
    fn notify(&self, from: &str, title: &str, text: &str);
    fn apps(&self) -> Vec<Choice>;
    fn launch(&self, app: &str);
    fn run(&self, program: &str, args: &[String]) -> Result<Output, String>;
    fn start(&self, program: &str, args: &[String]) -> Result<(), String>;
    fn ask(&self, from: &str, title: &str, value: &str, secret: bool) -> Option<String>;
    fn pick(&self, from: &str, title: &str, options: &[Choice], many: bool) -> Option<Vec<String>>;
    /// Asks the user for one of the plugin's settings and keeps it. `now` is empty for a secret.
    fn setup(&self, plugin: &str, setting: &crate::Setting, now: &Value) -> bool;
    /// A yes or no from the user, asked by the bar itself about something that deserves a second look.
    fn confirm(&self, from: &str, text: &str) -> bool;
    /// Opens the plugin's panel (`first`), changes it, or closes it. `n` tells one from the next.
    fn panel(&self, plugin: &str, n: i64, first: bool, panel: Option<Panel>);
    /// A picture for a panel, as it came over the network.
    fn picture(&self, plugin: &str, name: &str, bytes: &[u8]) -> Result<(), String>;
    fn batteries(&self) -> Vec<Battery>;
    fn power(&self) -> Result<Power, String>;
    fn set_power(&self, profile: &str) -> Result<(), String>;
}

pub struct Setup {
    pub manifest: Manifest,
    pub script: String,
    pub settings: Map<String, Value>,
    /// Where `bar.store` is kept.
    pub data: PathBuf,
}

enum In {
    Event(Value),
    Settings(Map<String, Value>),
    /// The answer to something it waits for.
    Done(Value),
    Stop,
}

/// A running plugin; it ends when this is dropped.
pub struct Running {
    tx: Sender<In>,
    stop: Arc<AtomicBool>,
}

impl Running {
    pub fn start(setup: Setup, host: Arc<dyn Host>) -> Running {
        let (tx, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let (tx2, stop2) = (tx.clone(), stop.clone());
        let id = setup.manifest.id.clone();
        let h = host.clone();
        let made = std::thread::Builder::new().name(format!("plugin {id}")).stack_size(4 << 20).spawn(move || live(setup, h, tx2, rx, stop2));
        if let Err(e) = made {
            host.problem(&id, Some(format!("could not start: {e}")));
        }
        Running { tx, stop }
    }
    pub fn click(&self, part: &str) {
        let _ = self.tx.send(In::Event(json!({ "type": "click", "id": part })));
    }
    /// Up is positive.
    pub fn scroll(&self, part: &str, by: i32) {
        let _ = self.tx.send(In::Event(json!({ "type": "scroll", "id": part, "by": by })));
    }
    pub fn menu(&self, entry: &str) {
        let _ = self.tx.send(In::Event(json!({ "type": "menu", "id": entry })));
    }
    /// A click in panel `n` (`card:ID`, `button:0`, `back`), or that it is `closed`.
    pub fn panel(&self, n: i64, what: &str) {
        let _ = self.tx.send(In::Event(json!({ "type": "panel", "id": n, "what": what })));
    }
    pub fn settings(&self, s: Map<String, Value>) {
        let _ = self.tx.send(In::Settings(s));
    }
}
impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.tx.send(In::Stop);
    }
}

/// Memory for a plugin, up to its limit. QuickJS can lose the error when there is no more halfway through
/// a job, and the plugin would just fall silent; `short` remembers that it happened.
struct Meter {
    used: usize,
    short: Rc<Cell<bool>>,
}
impl Meter {
    fn room(&self, more: usize) -> bool {
        let ok = self.used.saturating_add(more) <= MEMORY;
        if !ok {
            self.short.set(true);
        }
        ok
    }
    fn took(&mut self, p: *mut u8) -> *mut u8 {
        if p.is_null() {
            self.short.set(true);
        } else {
            self.used += unsafe { RustAllocator::usable_size(p) } + 16;
        }
        p
    }
}
// Everything is handed on to `RustAllocator`; this only counts, and refuses what is too much.
unsafe impl Allocator for Meter {
    fn alloc(&mut self, size: usize) -> *mut u8 {
        if !self.room(size) {
            return std::ptr::null_mut();
        }
        let p = RustAllocator.alloc(size);
        self.took(p)
    }
    fn calloc(&mut self, count: usize, size: usize) -> *mut u8 {
        if count == 0 || size == 0 || !self.room(count.saturating_mul(size)) {
            return std::ptr::null_mut();
        }
        let p = RustAllocator.calloc(count, size);
        self.took(p)
    }
    unsafe fn dealloc(&mut self, p: *mut u8) {
        self.used -= RustAllocator::usable_size(p) + 16;
        RustAllocator.dealloc(p)
    }
    unsafe fn realloc(&mut self, p: *mut u8, size: usize) -> *mut u8 {
        let old = RustAllocator::usable_size(p);
        if !self.room(size.saturating_sub(old)) {
            return std::ptr::null_mut();
        }
        let q = RustAllocator.realloc(p, size);
        if q.is_null() {
            self.short.set(true);
            return q;
        }
        self.used -= old + 16;
        self.took(q)
    }
    unsafe fn usable_size(p: *mut u8) -> usize {
        RustAllocator::usable_size(p)
    }
}

/// The side of the sandbox that is Rust.
struct Inside {
    m: Arc<Manifest>,
    host: Arc<dyn Host>,
    tx: Sender<In>,
    settings: RefCell<Map<String, Value>>,
    timers: RefCell<Vec<(Instant, i64)>>,
    last: RefCell<Option<Shown>>,
    store: RefCell<Map<String, Value>>,
    data: PathBuf,
    agent: ureq::Agent,
    pins: Arc<Pins>,
    busy: Arc<AtomicUsize>,
    asking: Arc<AtomicBool>,
    links: RefCell<HashMap<i64, crate::channel::Link>>,
    troubled: Cell<bool>,
    /// Told already: the same thing every few seconds would only fill the log.
    told: RefCell<String>,
}

impl Inside {
    fn call(&self, op: &str, a: Value) -> Result<Value, String> {
        let p = &self.m.permissions;
        let s = |k: &str| a[k].as_str().unwrap_or_default().to_string();
        let id = a["id"].as_i64().unwrap_or(0);
        let need = |on: bool, what: &str| if on { Ok(()) } else { Err(format!("not allowed: plugin.toml has no {what} under [permissions]")) };
        let host = self.host.clone();
        match op {
            "show" => {
                let mut parts: Vec<Part> = serde_json::from_value(a["parts"].clone()).map_err(|e| format!("a part has something wrong: {e}"))?;
                let mut menu: Vec<Entry> = serde_json::from_value(a["menu"].clone()).map_err(|e| e.to_string())?;
                tidy(&mut parts, &mut menu);
                if let Some(p) = parts.iter().find(|p| !p.icon.is_empty() && crate::icon(&p.icon).is_none()) {
                    return Err(format!("there is no icon {:?}{}", p.icon, crate::near(&p.icon)));
                }
                if self.troubled.replace(false) {
                    host.problem(&self.m.id, None);
                }
                let now = Shown { parts, menu };
                if self.last.borrow().as_ref() != Some(&now) {
                    *self.last.borrow_mut() = Some(now.clone());
                    host.show(&self.m.id, now);
                }
            }
            "timer" => {
                let t = a["seconds"].as_f64().unwrap_or(1.0).clamp(0.0, 86400.0 * 30.0);
                let mut v = self.timers.borrow_mut();
                if v.len() >= 200 {
                    return Err("too many timers".into());
                }
                v.push((Instant::now() + Duration::from_secs_f64(t), id));
            }
            "error" => self.trouble(&s("text")),
            "icon" => return Ok(json!(crate::icon(&s("name")).is_some())),
            "log" => host.log(&self.m.id, &s("text")),
            "get" => return Ok(self.store.borrow().get(&s("key")).cloned().unwrap_or(Value::Null)),
            "set" => {
                let mut m = self.store.borrow_mut();
                let old = m.insert(s("key"), a["value"].clone());
                let text = Value::Object(m.clone()).to_string();
                if text.len() > STORE {
                    match old {
                        Some(o) => m.insert(s("key"), o),
                        None => m.remove(&s("key")),
                    };
                    return Err("bar.store holds at most 1 MB".into());
                }
                crate::write_private(&self.data, text.as_bytes()).map_err(|e| format!("could not save: {e}"))?;
            }
            "open" => {
                need(p.open, "open = true")?;
                let u = url::Url::parse(&s("url")).map_err(|e| e.to_string())?;
                if !matches!(u.scheme(), "http" | "https") {
                    return Err("bar.open opens http and https addresses only".into());
                }
                host.open(u.as_str());
            }
            "notify" => {
                need(p.notify, "notify = true")?;
                host.notify(&self.m.name, &s("title"), &s("text"));
            }
            "launch" => {
                need(p.apps, "apps = true")?;
                host.launch(&s("app"));
            }
            "apps" => {
                need(p.apps, "apps = true")?;
                self.later(id, move || Ok(json!(host.apps())))?;
            }
            "run" | "start" => {
                let (program, args) = (s("program"), a["args"].as_array().into_iter().flatten().map(|v| v.as_str().unwrap_or_default().to_string()).collect::<Vec<_>>());
                if !p.runs(&program) {
                    return Err(format!("not allowed to run {program:?}: it is not in permissions.run"));
                }
                if op == "start" {
                    host.start(&program, &args)?;
                } else {
                    self.later(id, move || host.run(&program, &args).map(|o| json!(o)))?;
                }
            }
            "setup" => {
                let key = s("key");
                let set = self.m.settings.iter().find(|x| x.key == key).cloned().ok_or(format!("there is no setting {key:?}"))?;
                if self.asking.swap(true, Ordering::AcqRel) {
                    return Err("one question at a time".into());
                }
                let now = if set.kind == Kind::Secret { json!("") } else { self.settings.borrow().get(&key).cloned().unwrap_or(Value::Null) };
                let (asking, plugin) = (self.asking.clone(), self.m.id.clone());
                let started = self.later(id, move || {
                    let r = host.setup(&plugin, &set, &now);
                    asking.store(false, Ordering::Release);
                    Ok(json!(r))
                });
                if started.is_err() {
                    self.asking.store(false, Ordering::Release);
                }
                started?;
            }
            "ask" | "pick" => {
                if self.asking.swap(true, Ordering::AcqRel) {
                    return Err("one question at a time".into());
                }
                let (from, title, value, secret, many) = (self.m.name.clone(), s("title"), s("value"), a["secret"] == true, a["many"] == true);
                let options: Vec<Choice> = serde_json::from_value(a["options"].clone()).unwrap_or_default();
                let (asking, ask) = (self.asking.clone(), op == "ask");
                let started = self.later(id, move || {
                    let r = if ask { json!(host.ask(&from, &title, &value, secret)) } else { json!(host.pick(&from, &title, &options, many)) };
                    asking.store(false, Ordering::Release);
                    Ok(r)
                });
                if started.is_err() {
                    self.asking.store(false, Ordering::Release);
                }
                started?;
            }
            "batteries" => {
                need(p.battery, "battery = true")?;
                self.later(id, move || Ok(json!(host.batteries())))?;
            }
            "power" => {
                need(p.power, "power = true")?;
                self.later(id, move || host.power().map(|p| json!(p)))?;
            }
            "setPower" => {
                need(p.power, "power = true")?;
                let to = s("profile");
                self.later(id, move || host.set_power(&to).map(|_| Value::Null))?;
            }
            "fetch" | "picture" => {
                let set = self.settings.borrow();
                let url = p.reaches(&s("url"), |k| set.get(k).and_then(|v| v.as_str()).map(str::to_string))?;
                let (agent, pins) = (self.agent.clone(), self.pins.clone());
                if op == "fetch" {
                    self.later(id, move || {
                        let (status, headers, body) = request(&agent, &pins, url, &a)?;
                        Ok(json!({ "status": status, "headers": headers, "body": String::from_utf8_lossy(&body) }))
                    })?;
                } else {
                    let (plugin, name) = (self.m.id.clone(), s("name"));
                    self.later(id, move || {
                        let (status, _, body) = request(&agent, &pins, url, &a)?;
                        if status == 200 {
                            host.picture(&plugin, &name, &body)?;
                        }
                        Ok(json!({ "status": status }))
                    })?;
                }
            }
            "trust" => {
                let set = self.settings.borrow();
                let url = p.typed().reaches(&s("url"), |k| set.get(k).and_then(|v| v.as_str()).map(str::to_string))?;
                if url.scheme() != "https" {
                    return Err("only https addresses have a certificate".into());
                }
                if self.asking.swap(true, Ordering::AcqRel) {
                    return Err("one question at a time".into());
                }
                let (agent, pins, asking, from) = (self.agent.clone(), self.pins.clone(), self.asking.clone(), self.m.name.clone());
                let started = self.later(id, move || {
                    let r = trust(&agent, &pins, &url, |t| host.confirm(&from, t));
                    asking.store(false, Ordering::Release);
                    r.map(|y| json!(y))
                });
                if started.is_err() {
                    self.asking.store(false, Ordering::Release);
                }
                started?;
            }
            "panel" => {
                let mut panel: Option<Panel> = serde_json::from_value(a["panel"].clone()).map_err(|e| format!("the panel has something wrong: {e}"))?;
                if let Some(p) = &mut panel {
                    p.tidy();
                    if let Some(i) = p.icons().find(|i| crate::icon(i).is_none()) {
                        return Err(format!("there is no icon {i:?}{}", crate::near(i)));
                    }
                }
                host.panel(&self.m.id, id, a["first"] == true, panel);
            }
            "connect" => {
                let name = s("channel");
                need(p.channels.contains(&name), &format!("channels = [\"{name}\"]"))?;
                let tx = self.tx.clone();
                let link = crate::channel::Link::open(&name, &a["hello"], move |m| {
                    let _ = tx.send(In::Event(match m {
                        Ok(v) => json!({ "type": "message", "id": id, "message": v }),
                        Err(why) => json!({ "type": "closed", "id": id, "why": why }),
                    }));
                })?;
                let mut l = self.links.borrow_mut();
                if l.len() >= 4 {
                    return Err("too many channels".into());
                }
                l.insert(id, link);
            }
            "send" => {
                let l = self.links.borrow();
                l.get(&id).ok_or("this channel is closed")?.send(&a["message"])?;
            }
            "disconnect" => {
                self.links.borrow_mut().remove(&id);
            }
            _ => return Err(format!("unknown: {op}")),
        }
        Ok(Value::Null)
    }

    /// Work that takes time, on a thread of its own; the answer comes back as an event.
    fn later(&self, id: i64, f: impl FnOnce() -> Result<Value, String> + Send + 'static) -> Result<(), String> {
        if self.busy.fetch_add(1, Ordering::AcqRel) >= BUSY {
            self.busy.fetch_sub(1, Ordering::AcqRel);
            return Err(format!("more than {BUSY} things under way at once"));
        }
        let (tx, busy) = (self.tx.clone(), self.busy.clone());
        let r = std::thread::Builder::new().name("plugin work".into()).spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| Err("failed inside".into()));
            busy.fetch_sub(1, Ordering::AcqRel);
            let _ = tx.send(In::Done(match r {
                Ok(v) => json!({ "type": "done", "id": id, "value": v }),
                Err(e) => match e.strip_prefix(CERTIFICATE) {
                    Some(e) => json!({ "type": "done", "id": id, "error": e, "code": "certificate" }),
                    None => json!({ "type": "done", "id": id, "error": e }),
                },
            }));
        });
        r.map(|_| ()).map_err(|e| {
            self.busy.fetch_sub(1, Ordering::AcqRel);
            e.to_string()
        })
    }

    fn trouble(&self, text: &str) {
        self.troubled.set(true);
        // The author's own lines are what helps, not where in here it surfaced.
        let text = text.lines().filter(|l| !l.contains("(eval_script")).collect::<Vec<_>>().join("\n");
        if *self.told.borrow() != text {
            self.host.log(&self.m.id, &text);
            *self.told.borrow_mut() = text.clone();
        }
        self.host.problem(&self.m.id, Some(text.lines().next().unwrap_or_default().chars().take(160).collect()));
    }
}

/// Asks the user whether to trust the certificate this address made for itself. Nothing is sent there
/// before: the connection ends as soon as it has shown the certificate.
fn trust(agent: &ureq::Agent, pins: &Pins, url: &url::Url, confirm: impl Fn(&str) -> bool) -> Result<bool, String> {
    let at = origin(url);
    let tried = agent.head(format!("https://{at}/")).call();
    let Some(print) = pins.refused(&at) else { return tried.map(|_| true).map_err(|e| format!("could not reach {at}: {e}")) };
    let shown = print.to_uppercase().as_bytes().chunks(2).map(|b| String::from_utf8_lossy(b).into_owned()).collect::<Vec<_>>();
    let shown = shown.chunks(16).map(|l| l.join(":")).collect::<Vec<_>>().join("\n");
    let text = match pins.known(&at) {
        None => format!("{at} uses a certificate it made itself, as most devices at home do.\n\nTrust it if this is your device and you are on your own network. From then on only this certificate is accepted there.\n\nSHA-256:\n{shown}"),
        Some(_) => format!("{at} answers with ANOTHER certificate than the one you trusted.\n\nThat is normal after the device was reset, replaced or updated. Otherwise something may be posing as it: do not trust it then.\n\nSHA-256:\n{shown}"),
    };
    if !confirm(&text) {
        return Ok(false);
    }
    pins.trust(&at, &print)?;
    Ok(true)
}

fn request(agent: &ureq::Agent, pins: &Pins, url: url::Url, a: &Value) -> Result<(u16, Map<String, Value>, Vec<u8>), String> {
    let at = origin(&url);
    let shown = url.host_str().unwrap_or_default().to_string();
    let mut b = ureq::http::Request::builder().method(a["method"].as_str().unwrap_or("GET")).uri(url.as_str());
    for (k, v) in a["headers"].as_object().into_iter().flatten() {
        if ["host", "content-length", "transfer-encoding"].contains(&k.to_lowercase().as_str()) {
            return Err(format!("the header {k} cannot be set"));
        }
        b = b.header(k, v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string()));
    }
    let say = |e: ureq::Error| match (pins.refused(&at), pins.known(&at)) {
        (Some(_), None) => format!("{CERTIFICATE}{shown} uses a certificate it made itself, which has to be trusted first"),
        (Some(_), Some(_)) => format!("{CERTIFICATE}{shown} answers with another certificate than the one you trusted"),
        _ => format!("could not reach {shown}: {e}"),
    };
    let r = match a["body"].as_str() {
        Some(t) => agent.run(b.body(t.as_bytes().to_vec()).map_err(|e| e.to_string())?),
        None => agent.run(b.body(()).map_err(|e| e.to_string())?),
    }
    .map_err(say)?;
    let headers: Map<String, Value> = r.headers().iter().map(|(k, v)| (k.to_string(), json!(String::from_utf8_lossy(v.as_bytes())))).collect();
    let status = r.status().as_u16();
    let body = r.into_body().into_with_config().limit(BODY).read_to_vec().map_err(say)?;
    Ok((status, headers, body))
}

/// One for each plugin, so connections are kept but nothing is shared between them. Redirects are
/// handed to the plugin: following them here could lead out of what was allowed.
pub fn agent(pins: Arc<Pins>) -> ureq::Agent {
    use ureq::unversioned::{resolver::DefaultResolver, transport::*};
    let config = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .allow_non_standard_methods(true)
        .proxy(None)
        .user_agent("BetterBottomBar")
        .timeout_connect(Some(Duration::from_secs(8)))
        .timeout_global(Some(Duration::from_secs(25)))
        .build();
    ureq::Agent::with_parts(config, ().chain(TcpConnector::default()).chain(Own::new(pins)), DefaultResolver::default())
}

fn live(setup: Setup, host: Arc<dyn Host>, tx: Sender<In>, rx: Receiver<In>, stop: Arc<AtomicBool>) {
    let id = setup.manifest.id.clone();
    let store = std::fs::read_to_string(&setup.data).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let pins = Arc::new(Pins::open(setup.data.with_extension("trust")));
    let inside = Rc::new(Inside {
        m: Arc::new(setup.manifest),
        host: host.clone(),
        tx,
        settings: RefCell::new(setup.settings.clone()),
        timers: Default::default(),
        last: RefCell::new(None),
        store: RefCell::new(store),
        data: setup.data,
        agent: agent(pins.clone()),
        pins,
        busy: Default::default(),
        asking: Default::default(),
        links: Default::default(),
        troubled: Cell::new(false),
        told: Default::default(),
    });
    if let Err(e) = turns(&setup.script, setup.settings, &inside, rx, &stop) {
        if !stop.load(Ordering::Relaxed) {
            inside.trouble(&e);
            host.show(&id, Shown::default());
        }
    }
    // Links close with it.
    inside.links.borrow_mut().clear();
}

fn turns(script: &str, settings: Map<String, Value>, inside: &Rc<Inside>, rx: Receiver<In>, stop: &Arc<AtomicBool>) -> Result<(), String> {
    let short = Rc::new(Cell::new(false));
    let rt = Runtime::new_with_alloc(Meter { used: 0, short: short.clone() }).map_err(|e| e.to_string())?;
    rt.set_max_stack_size(1 << 20);
    let until = Rc::new(Cell::new(Instant::now() + TURN));
    let over = Rc::new(Cell::new(false));
    {
        let (until, over, stop) = (until.clone(), over.clone(), stop.clone());
        rt.set_interrupt_handler(Some(Box::new(move || {
            let late = Instant::now() > until.get();
            over.set(over.get() || late);
            late || stop.load(Ordering::Relaxed)
        })));
    }
    // Promises that failed with nobody listening. Someone may still come to, until the turn is over;
    // each is held until then, so that its address stays its own.
    type Lost = (usize, Persistent<rquickjs::Value<'static>>, String);
    let lost: Rc<RefCell<Vec<Lost>>> = Default::default();
    {
        let lost = lost.clone();
        rt.set_host_promise_rejection_tracker(Some(Box::new(move |ctx, promise, why, heard| {
            let at = unsafe { rquickjs::qjs::JS_VALUE_GET_PTR(promise.as_raw()) } as usize;
            if heard {
                lost.borrow_mut().retain(|l| l.0 != at);
            } else if lost.borrow().len() < 20 {
                let text = words(&why);
                lost.borrow_mut().push((at, Persistent::save(&ctx, promise), text));
            }
        })));
    }
    let context = Context::full(&rt).map_err(|e| e.to_string())?;
    let first = json!({ "type": "settings", "first": true, "settings": settings }).to_string();
    // On one line with the script's first, so line numbers in errors are the author's.
    let wrapped = format!("(async () => {{ 'use strict'; {script}\n}})()");
    let deliver = context.with(|ctx| -> Result<Persistent<Function<'static>>, String> {
        let me = inside.clone();
        let f = Function::new(ctx.clone(), move |op: String, args: String| -> String {
            let r = serde_json::from_str(&args).map_err(|e| e.to_string()).and_then(|a| me.call(&op, a));
            match r {
                Ok(v) => json!({ "ok": v }),
                Err(e) => json!({ "error": e }),
            }
            .to_string()
        })
        .map_err(|e| e.to_string())?;
        ctx.globals().set("__host", f).map_err(|e| e.to_string())?;
        let deliver: Function = ctx.eval(include_str!("prelude.js")).catch(&ctx).map_err(|e| e.to_string())?;
        deliver.call::<_, ()>((first,)).catch(&ctx).map_err(|e| e.to_string())?;
        Ok(Persistent::save(&ctx, deliver))
    })?;
    // The script itself, its promise watched so a failure after an `await` is told too.
    context.with(|ctx| -> Result<(), String> {
        until.set(Instant::now() + TURN);
        let opts = {
            let mut o = rquickjs::context::EvalOptions::default();
            o.filename = Some("main.js".into());
            o
        };
        let p: rquickjs::Value = ctx.eval_with_options(wrapped, opts).catch(&ctx).map_err(|e| if over.get() { LATE.into() } else { e.to_string() })?;
        if let Some(p) = p.as_promise() {
            let me = inside.clone();
            let failed = Function::new(ctx.clone(), move |e: rquickjs::Value| {
                me.trouble(&words(&e));
            })
            .map_err(|e| e.to_string())?;
            if over.get() {
                return Err(LATE.into());
            }
            let catch: Function = p.get("catch").map_err(|e| e.to_string())?;
            catch.call::<_, ()>((rquickjs::function::This(p.clone()), failed)).catch(&ctx).map_err(|e| e.to_string())?;
        }
        Ok(())
    })?;
    let work = || -> Result<(), String> {
        while rt.is_job_pending() {
            // Promises keep their failures to themselves; what comes out here nobody else will tell,
            // such as the memory running out halfway.
            let failed = context.with(|ctx| ctx.drain_jobs().err().map(|e| e.into_value(&ctx).map_or_else(|e| e.to_string(), |v| words(&v))));
            if let Some(text) = failed.filter(|_| !over.get() && !stop.load(Ordering::Relaxed)) {
                inside.trouble(&text);
            }
            if over.get() || Instant::now() > until.get() {
                return Err(LATE.into());
            }
            if stop.load(Ordering::Relaxed) {
                break;
            }
        }
        if over.get() {
            return Err(LATE.into());
        }
        Ok(())
    };
    let jobs = || -> Result<(), String> {
        let r = work();
        let left = lost.take();
        if r.is_ok() {
            for (_, _, text) in &left {
                inside.trouble(text);
            }
            if short.replace(false) {
                inside.trouble("out of memory: a plugin may use 64 MB");
            }
        }
        r
    };
    jobs()?;
    let turn = |event: Value| -> Result<(), String> {
        until.set(Instant::now() + TURN);
        context.with(|ctx| {
            if let Ok(f) = deliver.clone().restore(&ctx) {
                if let Err(e) = f.call::<_, ()>((event.to_string(),)).catch(&ctx) {
                    if !over.get() {
                        inside.trouble(&e.to_string());
                    }
                }
            }
        });
        jobs()
    };
    loop {
        let now = Instant::now();
        let due: Vec<i64> = {
            let mut t = inside.timers.borrow_mut();
            let (ripe, rest): (Vec<_>, Vec<_>) = t.drain(..).partition(|x| x.0 <= now);
            *t = rest;
            ripe.into_iter().map(|x| x.1).collect()
        };
        for id in due {
            turn(json!({ "type": "timer", "id": id }))?;
        }
        let wait = inside.timers.borrow().iter().map(|t| t.0.saturating_duration_since(Instant::now())).min();
        let got = match wait {
            Some(w) => rx.recv_timeout(w),
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match got {
            Ok(In::Stop) | Err(RecvTimeoutError::Disconnected) => return Ok(()),
            Err(RecvTimeoutError::Timeout) => {}
            Ok(In::Event(e)) | Ok(In::Done(e)) => turn(e)?,
            Ok(In::Settings(s)) => {
                *inside.settings.borrow_mut() = s.clone();
                turn(json!({ "type": "settings", "settings": s }))?;
            }
        }
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
    }
}

/// An error as its author should read it.
fn words(e: &rquickjs::Value) -> String {
    if e.is_null() {
        // What QuickJS throws when there is no room left for an error either.
        return "out of memory (or the plugin threw null)".into();
    }
    let part = |k: &str| e.as_object().and_then(|o| o.get::<_, Option<String>>(k).ok().flatten());
    match (part("message"), e.as_string().and_then(|s| s.to_string().ok())) {
        (Some(m), _) => format!("{}: {m}\n{}", part("name").unwrap_or_default(), part("stack").unwrap_or_default()),
        (None, Some(t)) => t,
        (None, None) => format!("{e:?}"),
    }
}

/// The settings as the plugin gets them: every one there, and of its kind.
pub fn effective(m: &Manifest, set: &Map<String, Value>) -> Map<String, Value> {
    m.settings
        .iter()
        .map(|s| {
            let v = set.get(&s.key).filter(|v| s.fits(v)).cloned().unwrap_or_else(|| s.start());
            let v = match (&v, s.kind) {
                (Value::String(t), Kind::Url) => {
                    // People type `homeassistant.local:8123`.
                    let t = t.trim().trim_end_matches('/');
                    json!(match t.split_once("://") {
                        _ if t.is_empty() => String::new(),
                        // A key must not go out in the clear because of a missing letter.
                        Some((_, rest)) if s.https => format!("https://{rest}"),
                        Some(_) => t.to_string(),
                        None => format!("{}://{t}", if s.https { "https" } else { "http" }),
                    })
                }
                (Value::String(t), Kind::Secret) => json!(t.trim()),
                _ => v,
            };
            (s.key.clone(), v)
        })
        .collect()
}
