//! Plugins in their sandbox, with a host that writes down what reaches it.

use bbb_plugins::*;
use serde_json::{json, Map, Value};
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Seen {
    shown: Vec<Shown>,
    said: Vec<String>,
    wrong: Vec<String>,
}
/// What it was told, whether its user says yes, and the last panel.
#[derive(Default)]
struct Book(Mutex<Seen>, Mutex<bool>, std::sync::atomic::AtomicI64);
impl Book {
    fn say(&self, s: String) {
        self.0.lock().unwrap().said.push(s);
    }
    fn wait(&self, what: &str, f: impl Fn(&Seen) -> bool) {
        let t = Instant::now();
        while !f(&self.0.lock().unwrap()) {
            let s = self.0.lock().unwrap();
            assert!(t.elapsed() < Duration::from_secs(6), "never came: {what}\nsaid {:?}\nwrong {:?}\nshown {:?}", s.said, s.wrong, s.shown.last());
            drop(s);
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    fn text(&self, t: &str) {
        self.wait(t, |s| s.shown.last().is_some_and(|s| s.parts.first().is_some_and(|p| p.text == t)));
    }
    fn wrong(&self, t: &str) {
        self.wait(t, |s| s.wrong.iter().any(|w| w.contains(t)));
    }
}
impl Host for Book {
    fn show(&self, _: &str, s: Shown) {
        self.0.lock().unwrap().shown.push(s);
    }
    fn problem(&self, _: &str, t: Option<String>) {
        self.0.lock().unwrap().wrong.extend(t);
    }
    fn log(&self, _: &str, t: &str) {
        self.say(format!("log {t}"));
    }
    fn open(&self, u: &str) {
        self.say(format!("open {u}"));
    }
    fn notify(&self, f: &str, a: &str, b: &str) {
        self.say(format!("notify {f} {a} {b}"));
    }
    fn apps(&self) -> Vec<Choice> {
        vec![]
    }
    fn launch(&self, a: &str) {
        self.say(format!("launch {a}"));
    }
    fn run(&self, p: &str, a: &[String]) -> Result<Output, String> {
        self.say(format!("run {p} {a:?}"));
        Ok(Output { code: 0, out: "hi".into(), err: String::new() })
    }
    fn start(&self, p: &str, _: &[String]) -> Result<(), String> {
        self.say(format!("start {p}"));
        Ok(())
    }
    fn ask(&self, f: &str, t: &str, _: &str, _: bool) -> Option<String> {
        Some(format!("{f}/{t}"))
    }
    fn pick(&self, _: &str, _: &str, o: &[Choice], _: bool) -> Option<Vec<String>> {
        Some(vec![o.last()?.id.clone()])
    }
    fn setup(&self, _: &str, s: &Setting, now: &Value) -> bool {
        self.say(format!("setup {} {now}", s.key));
        true
    }
    fn confirm(&self, _: &str, t: &str) -> bool {
        self.say(format!("confirm {t}"));
        *self.1.lock().unwrap()
    }
    fn panel(&self, _: &str, n: i64, first: bool, p: Option<Panel>) {
        self.2.store(n, std::sync::atomic::Ordering::Relaxed);
        let p = p.unwrap_or_default();
        self.say(format!("panel {first} {} {}", p.title, p.cards.iter().map(|c| format!("[{} {} {}]", c.id, c.label, c.clicks)).collect::<Vec<_>>().join(" ")));
    }
    fn picture(&self, _: &str, name: &str, b: &[u8]) -> Result<(), String> {
        self.say(format!("picture {name} {}", b.len()));
        Ok(())
    }
    fn batteries(&self) -> Vec<Battery> {
        vec![]
    }
    fn power(&self) -> Result<Power, String> {
        Err("none".into())
    }
    fn set_power(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
}

fn data(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("bbb-test-{}-{name}.json", std::process::id()))
}
fn run(name: &str, extra: &str, set: Value, script: &str) -> (Arc<Book>, Running) {
    let m = Manifest::parse(&format!("id = \"test\"\nname = \"Test\"\nversion = \"1.0\"\napi = 1\n{extra}")).unwrap();
    let set: Map<String, Value> = set.as_object().cloned().unwrap_or_default();
    let b = Arc::new(Book::default());
    let r = Running::start(Setup { settings: engine::effective(&m, &set), manifest: m, script: script.into(), data: data(name) }, b.clone());
    (b, r)
}

#[test]
fn it_shows_and_answers() {
    let (b, r) = run("a", "", json!({}), "let n = 0; const draw = () => bar.show([{ id: 'x', icon: 'mdi:lightbulb', text: `n ${n}`, on: n > 0, click() { n++; draw(); }, scroll(by) { n += by * 10; draw(); }, menu: [{ label: 'Zero', async click() { await null; n = 0; draw(); } }] }]); draw();");
    b.text("n 0");
    r.click("x");
    b.text("n 1");
    r.scroll("x", 1);
    b.text("n 11");
    let entry = b.0.lock().unwrap().shown.last().unwrap().parts[0].menu[0].clone();
    assert!(entry.clicks && entry.label == "Zero");
    r.menu(&entry.id);
    b.text("n 0");
    r.click("nothing");
    assert!(b.0.lock().unwrap().wrong.is_empty());
}

#[test]
fn time_passes_and_things_are_kept() {
    let _ = std::fs::remove_file(data("b"));
    let (b, r) = run("b", "", json!({}), "bar.store.set('was', bar.store.get('was', 0) + 1); let n = 0; const t = bar.every(0.2, () => { n++; if (n === 3) { bar.stop(t); bar.after(0.1, () => bar.show([{ text: 'three ' + bar.store.get('was') }])); } });");
    b.text("three 1");
    drop(r);
    let (b, _r) = run("b", "", json!({}), "bar.show([{ text: String(bar.store.get('was')) }])");
    b.text("1");
    let _ = std::fs::remove_file(data("b"));
}

#[test]
fn nothing_is_allowed_that_was_not_asked_for() {
    let script = |s: &str| format!("bar.show([{{ text: 'up' }}]); {s}");
    for (s, why) in [
        ("bar.open('https://x.com')", "open"),
        ("bar.launch('x')", "apps"),
        ("bar.notify('x')", "notify"),
        ("bar.start('sh', ['-c', 'x'])", "not allowed to run"),
        ("await bar.run('sh')", "not allowed to run"),
        ("await bar.fetch('https://x.com')", "not allowed to connect"),
        ("await bar.batteries()", "battery"),
        ("await bar.power.set('x')", "power"),
        ("bar.channel('discord', {})", "channels"),
        ("await bar.apps()", "apps"),
    ] {
        let (b, _r) = run("c", "", json!({}), &script(s));
        b.wrong(why);
        assert!(b.0.lock().unwrap().said.iter().all(|s| s.starts_with("log ")), "{s}");
    }
    // Nor is there anything else to reach out with.
    let (b, _r) = run(
        "c",
        "",
        json!({}),
        "bar.show([{ text: ['require', 'process', 'fetch', 'XMLHttpRequest', 'WebSocket', 'Deno', 'os', 'std', '__host', '__main', 'Worker'].filter(k => k in globalThis).join() || 'clean' }])",
    );
    b.text("clean");
    // Even with what is allowed, only that.
    let (b, _r) = run("c", "[permissions]\nrun = [\"echo\"]\nopen = true\n", json!({}), "const r = await bar.run('echo', ['a']); let e = ''; try { bar.start('sh') } catch (x) { e = 'no sh' } try { bar.open('file:///etc/passwd') } catch (x) { e += ', no file' } bar.show([{ text: r.out + ' ' + e }])");
    b.text("hi no sh, no file");
}

/// One in a thread each: every one of them takes the whole of its time.
#[test]
fn one_that_runs_wild_is_stopped() {
    let wild = [
        ("a loop", "while (true) {}", "1.5 seconds"),
        ("promises", "const f = () => Promise.resolve().then(f); f();", ""),
        ("small promises", "const f = () => { queueMicrotask(f); }; f();", "1.5 seconds"),
        ("await", "(async () => { for (;;) await null; })()", "1.5 seconds"),
        ("a timer", "bar.every(0.2, () => { for (;;); })", "1.5 seconds"),
        ("a caught loop", "bar.show([{ text: 'up' }]); try { for (;;); } catch (e) { for (;;); }", "1.5 seconds"),
        ("memory", "const a = []; for (;;) a.push(new Array(100000).fill(1));", "memory"),
    ];
    std::thread::scope(|t| {
        for (n, (name, script, why)) in wild.into_iter().enumerate() {
            t.spawn(move || {
                let (b, _r) = run(&format!("d{n}"), "", json!({}), script);
                let since = Instant::now();
                match why {
                    // It grows as it goes: on a fast machine the memory is used up before the time.
                    "" => b.wait(name, |s| s.wrong.iter().any(|w| w.contains("1.5 seconds") || w.contains("memory"))),
                    _ => b.wrong(why),
                }
                println!("{name}: {:?}", since.elapsed());
            });
        }
    });
}

#[test]
fn mistakes_are_explained() {
    for (s, why) in [
        ("bar.show([{ icon: 'lightbulbs' }])", "there are"),
        ("bar.show([{ colour: 'red' }])", "colour"),
        ("nope()", "nope"),
        ("await null; throw new TypeError('late')", "late"),
        ("bar.after(0, async () => { await null; throw new Error('later') })", "later"),
        ("let x = ;", "unexpected token"),
        ("const g = async () => { throw new Error('unseen') }; g();", "unseen"),
        ("bar.after(0, () => { Promise.reject('just words') })", "just words"),
        ("queueMicrotask(() => { throw new Error('in a job') })", "in a job"),
    ] {
        let (b, _r) = run("e", "", json!({}), s);
        b.wrong(why);
    }
    // The line is the author's own.
    let (b, _r) = run("e", "", json!({}), "\n\nnope()");
    b.wait("line", |s| s.said.iter().any(|l| l.contains("main.js:3")));
}

#[test]
fn it_talks_to_the_address_it_was_given() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let mut b = vec![0; 4096];
            let mut n = s.read(&mut b).unwrap();
            while b.starts_with(b"POST") && !b[..n].ends_with(b"}") {
                n += s.read(&mut b[n..]).unwrap();
            }
            let t = String::from_utf8_lossy(&b[..n]).to_string();
            let (code, body) = if t.starts_with("GET /away") {
                ("302 Found\r\nLocation: http://example.com/", String::new())
            } else {
                ("200 OK", json!({ "auth": t.to_lowercase().contains("authorization: bearer abc"), "post": t.starts_with("POST") && t.ends_with("{\"a\":1}") }).to_string())
            };
            let _ = write!(s, "HTTP/1.1 {code}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    let extra = "[permissions]\nnetwork = [\"setting:url\"]\n[[settings]]\nkey = \"url\"\nlabel = \"U\"\ntype = \"url\"\n[[settings]]\nkey = \"token\"\nlabel = \"T\"\ntype = \"secret\"\n";
    let script = "const s = bar.settings; const r = await bar.fetch(s.url + '/x', { method: 'POST', headers: { Authorization: 'Bearer ' + s.token }, json: { a: 1 } }); const j = r.json(); const away = await bar.fetch(s.url + '/away'); await bar.setup('token'); bar.show([{ text: [r.ok, j.auth, j.post, away.status].join() }]);";
    let (b, r) = run("f", extra, json!({ "url": format!("127.0.0.1:{port}/"), "token": "abc" }), script);
    b.text("true,true,true,302");
    assert!(b.0.lock().unwrap().said.contains(&"setup token \"\"".to_string()), "a secret is not handed out to be shown");
    drop(r);
    let (b, r) = run("f", extra, json!({}), "bar.onSettings(() => bar.show([{ text: bar.settings.url }])); bar.show([{ text: 'none' + bar.settings.url }])");
    b.text("none");
    r.settings(json!({ "url": "http://new" }).as_object().cloned().unwrap());
    b.text("http://new");
}

#[test]
#[cfg(unix)]
fn it_talks_to_discord() {
    // A stand-in that speaks as Discord does, in a folder of its own.
    let dir = std::env::temp_dir().join(format!("bbb-run-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("discord-ipc-0");
    let _ = std::fs::remove_file(&path);
    let l = std::os::unix::net::UnixListener::bind(&path).unwrap();
    std::env::set_var("XDG_RUNTIME_DIR", &dir);
    let heard = Arc::new(Mutex::new(Vec::<String>::new()));
    let h = heard.clone();
    std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let read = |s: &mut std::os::unix::net::UnixStream| -> Option<(u32, Value)> {
            let mut head = [0; 8];
            s.read_exact(&mut head).ok()?;
            let mut b = vec![0; u32::from_le_bytes(head[4..].try_into().unwrap()) as usize];
            s.read_exact(&mut b).ok()?;
            Some((u32::from_le_bytes(head[..4].try_into().unwrap()), serde_json::from_slice(&b).unwrap()))
        };
        let send = |s: &mut std::os::unix::net::UnixStream, op: u32, v: Value| {
            let b = v.to_string();
            let mut f = op.to_le_bytes().to_vec();
            f.extend((b.len() as u32).to_le_bytes());
            f.extend(b.as_bytes());
            s.write_all(&f).unwrap();
        };
        let (op, hello) = read(&mut s).unwrap();
        assert_eq!((op, &hello), (0, &json!({ "v": 1, "client_id": "123" })));
        send(&mut s, 3, json!({ "ping": 1 }));
        send(&mut s, 1, json!({ "cmd": "DISPATCH", "evt": "READY", "data": {} }));
        let mut voice = json!({ "mute": false, "deaf": false });
        while let Some((op, m)) = read(&mut s) {
            if op == 4 {
                h.lock().unwrap().push("pong".into());
                continue;
            }
            let cmd = m["cmd"].as_str().unwrap().to_string();
            h.lock().unwrap().push(format!("{cmd}{}", if cmd == "SELECT_VOICE_CHANNEL" { m["args"]["channel_id"].to_string() } else { String::new() }));
            let mut then = None;
            let data = match cmd.as_str() {
                "AUTHENTICATE" => {
                    assert_eq!(m["args"]["access_token"], "tok");
                    json!({})
                }
                "GET_VOICE_SETTINGS" => voice.clone(),
                "SET_VOICE_SETTINGS" => {
                    for (k, v) in m["args"].as_object().unwrap() {
                        voice[k] = v.clone();
                    }
                    voice.clone()
                }
                "SELECT_VOICE_CHANNEL" => {
                    then = Some(json!({ "cmd": "DISPATCH", "evt": "VOICE_CHANNEL_SELECT", "data": { "channel_id": m["args"]["channel_id"] } }));
                    json!({})
                }
                "GET_CHANNEL" => json!({ "id": "77", "name": "Lounge", "voice_states": [{ "user": { "id": "1" } }, { "user": { "id": "2" } }] }),
                _ => Value::Null,
            };
            send(&mut s, 1, json!({ "cmd": cmd, "nonce": m["nonce"], "data": data, "evt": null }));
            if let Some(t) = then {
                send(&mut s, 1, t);
            }
        }
    });
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../plugins/discord");
    let m = Manifest::load(root.as_ref()).unwrap();
    let store = data("discord");
    std::fs::write(&store, json!({ "tokens": { "access": "tok", "refresh": "r" }, "favourites": [{ "id": "77", "name": "Lounge", "label": "Home: Lounge" }] }).to_string()).unwrap();
    let set = json!({ "client_id": "123", "client_secret": "s" }).as_object().cloned().unwrap();
    let b = Arc::new(Book::default());
    let r = Running::start(Setup { settings: engine::effective(&m, &set), manifest: m, script: std::fs::read_to_string(format!("{root}/main.js")).unwrap(), data: store.clone() }, b.clone());
    let has = |id: &'static str, icon: &'static str| move |s: &Seen| s.shown.last().is_some_and(|s| s.parts.iter().any(|p| p.id == id && p.icon == icon));
    b.wait("connected", has("mute", "microphone"));
    r.click("mute");
    b.wait("muted", has("mute", "microphone-off"));
    r.click("deafen");
    b.wait("deaf", has("deafen", "headphones-off"));
    r.click("mute");
    b.wait("both undone", |s| has("mute", "microphone")(s) && has("deafen", "headphones")(s));
    r.click("77");
    b.wait("joined", |s| s.shown.last().is_some_and(|s| s.parts.iter().any(|p| p.id == "leave" && p.text == "Lounge" && p.note == "2")));
    r.click("leave");
    b.wait("left", |s| s.shown.last().is_some_and(|s| s.parts.iter().all(|p| p.id != "leave") && s.parts.iter().any(|p| p.id == "77")));
    let heard = heard.lock().unwrap().join(" ");
    assert!(heard.contains("pong") && heard.contains("SELECT_VOICE_CHANNEL\"77\"") && heard.contains("SELECT_VOICE_CHANNELnull"), "{heard}");
    assert!(b.0.lock().unwrap().wrong.is_empty(), "{:?}", b.0.lock().unwrap().wrong);
    let _ = (std::fs::remove_file(store), std::fs::remove_dir_all(dir));
}

#[test]
fn a_failure_someone_hears_is_no_problem() {
    let (b, _r) = run("h", "", json!({}), "const p = Promise.reject(new Error('heard')); await null; try { await p } catch { bar.show([{ text: 'fine' }]) }");
    b.text("fine");
    std::thread::sleep(Duration::from_millis(100));
    assert!(b.0.lock().unwrap().wrong.is_empty());
}

#[allow(deprecated)] // ring, as the plugins use
/// A web server at home with a certificate of its own making, from `openssl`. Gives its port and what it was asked.
fn at_home(port: u16) -> (u16, Arc<Mutex<Vec<String>>>) {
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("bbb-home-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    std::fs::create_dir_all(&dir).unwrap();
    let ssl = |a: &str| assert!(std::process::Command::new("openssl").current_dir(&dir).args(a.split(' ')).output().expect("openssl").status.success(), "openssl {a}");
    ssl("req -x509 -newkey rsa:2048 -nodes -keyout k.pem -out c.der -outform DER -days 2 -subj /CN=unifi.local -addext subjectAltName=DNS:unifi.local");
    ssl("pkcs8 -topk8 -nocrypt -in k.pem -outform DER -out k.der");
    let (cert, key) = (std::fs::read(dir.join("c.der")).unwrap(), std::fs::read(dir.join("k.der")).unwrap());
    let _ = std::fs::remove_dir_all(&dir);
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![CertificateDer::from(cert)], PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key)))
        .unwrap();
    let (config, asked) = (Arc::new(config), Arc::new(Mutex::new(vec![])));
    let l = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
    let (port, log) = (l.local_addr().unwrap().port(), asked.clone());
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut s = rustls::StreamOwned::new(rustls::ServerConnection::new(config.clone()).unwrap(), s);
            let mut b = [0; 4096];
            if let Ok(n @ 1..) = s.read(&mut b) {
                log.lock().unwrap().push(String::from_utf8_lossy(&b[..n]).into_owned());
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nhome");
                s.conn.send_close_notify();
                let _ = s.flush();
            }
        }
    });
    (port, asked)
}

const HOME: &str = "[permissions]\nnetwork = [\"setting:url\", \"example.com\"]\n[[settings]]\nkey = \"url\"\nlabel = \"Address\"\ntype = \"url\"\nhttps = true\n";

#[test]
fn a_certificate_of_its_own_is_trusted_once_and_only_that_one() {
    let (port, asked) = at_home(0);
    // Typed without https, even against it: the key still never travels in the clear.
    let set = json!({ "url": format!("http://127.0.0.1:{port}") });
    let script = "const go = async () => { try { const r = await bar.fetch(bar.settings.url, { headers: { 'X-API-KEY': 'mine' } }); bar.show([{ text: r.text(), click: go }]); } catch (e) { bar.show([{ text: String(e.code), click: async () => { bar.log(await bar.trust(bar.settings.url)); await go(); } }]); } }; go();";
    let _ = std::fs::remove_file(data("tls").with_extension("trust"));
    let (b, r) = run("tls", HOME, set.clone(), script);
    b.text("certificate");
    assert!(asked.lock().unwrap().is_empty(), "the key went to someone unknown");
    // The user says no.
    r.click("0");
    b.wait("no", |s| s.said.iter().any(|s| s == "log false"));
    assert!(asked.lock().unwrap().is_empty());
    *b.1.lock().unwrap() = true;
    r.click("0");
    b.text("home");
    assert!(asked.lock().unwrap()[0].to_lowercase().contains("x-api-key: mine"));
    drop(r);
    // Kept over a restart.
    let (b, _r) = run("tls", HOME, set.clone(), script);
    b.text("home");
    // The same certificate elsewhere, or another here, is not what was trusted.
    let (other, asked) = at_home(0);
    let trust = std::fs::read_to_string(data("tls").with_extension("trust")).unwrap().replace(&port.to_string(), &other.to_string());
    std::fs::write(data("tls").with_extension("trust"), trust).unwrap();
    let (b, r) = run("tls", HOME, json!({ "url": format!("127.0.0.1:{other}") }), script);
    b.text("certificate");
    assert!(asked.lock().unwrap().is_empty());
    r.click("0");
    b.wait("told of the change", |s| s.said.iter().any(|s| s.contains("ANOTHER certificate")));
    let _ = std::fs::remove_file(data("tls").with_extension("trust"));
}

#[test]
fn trust_is_only_for_what_the_user_typed() {
    let (b, _r) = run("tls2", HOME, json!({ "url": "127.0.0.1:1" }), "await bar.trust('https://example.com/');");
    b.wrong("not allowed to connect to example.com");
}

#[test]
fn panels_open_change_and_close() {
    let script = "const p = bar.panel({ title: 'Cameras', note: null, back: () => bar.log('back'), closed: () => bar.log('gone', p.open), buttons: [{ icon: 'cctv', label: 'B', click: () => bar.log('button') }], cards: [{ id: 'a', label: 'Door', picture: 'a', click: () => p.show({ title: 'Door' }) }, { label: 'x'.repeat(99) }] });";
    let (b, r) = run("panel", "", json!({}), script);
    b.wait("open", |s| s.said.iter().any(|s| s.starts_with("panel true Cameras [a Door true]") && s.ends_with("x… false]")));
    let n = b.2.load(std::sync::atomic::Ordering::Relaxed);
    for (what, want) in [("button:0", "log button"), ("back", "log back"), ("card:a", "panel false Door"), ("closed", "log gone")] {
        r.panel(n, what);
        if what != "closed" {
            b.wait(want, |s| s.said.iter().any(|s| s.trim() == want));
        }
    }
    // Shown anew without `closed`, so nobody hears of it; what was shown last counts.
    r.click("nothing");
    assert!(b.0.lock().unwrap().wrong.is_empty());
    let (b, _r) = run("panel2", "", json!({}), "bar.panel({ cards: [{ icon: 'no-such-icon' }] });");
    b.wrong("there is no icon");
    let (b, _r) = run("panel3", "", json!({}), "bar.panel({ colour: 1 });");
    b.wrong("not colour");
}
