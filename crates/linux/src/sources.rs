//! What the islands show, gathered off the drawing thread: load from /proc, music over D-Bus.

use smithay_client_toolkit::reexports::calloop::channel::Sender;
use std::sync::mpsc::Receiver;
use std::time::Duration;

#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub cpu: f32,
    pub mem_used: u64,
    pub mem_total: u64,
    pub disk_free: u64,
    pub disk_total: u64,
    pub down: f64,
    pub up: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    /// The player's `.desktop` name, for its icon.
    pub app: String,
    pub art: String,
    pub bus: String,
}

pub enum Msg {
    Stats(Stats),
    Track(Option<Track>),
    Sound(Sound),
    Plugin(crate::plugs::Note),
    /// A window's picture, for the ones that open over its app.
    Picture(String, Option<tiny_skia::Pixmap>),
}

/// The default output, from PipeWire.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sound {
    /// 1.0 is 100 %; PipeWire allows more.
    pub volume: f32,
    pub muted: bool,
}

fn read_sound() -> Option<Sound> {
    let out = crate::desk::command("wpctl").args(["get-volume", "@DEFAULT_AUDIO_SINK@"]).output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout);
    let volume = s.split_whitespace().nth(1)?.parse().ok()?;
    Some(Sound { volume, muted: s.contains("MUTED") })
}

/// Read once, then again whenever PipeWire's Pulse side says a sink or the server changed.
pub fn sound(tx: Sender<Msg>) {
    std::thread::Builder::new()
        .name("sound".into())
        .spawn(move || {
            let mut last = read_sound();
            if let Some(s) = last {
                let _ = tx.send(Msg::Sound(s));
            }
            loop {
                let mut cmd = crate::desk::command("pactl");
                cmd.arg("subscribe").stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
                // It goes when the bar goes, however the bar ends.
                unsafe {
                    use std::os::unix::process::CommandExt;
                    cmd.pre_exec(|| {
                        libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                        Ok(())
                    });
                }
                let Ok(mut child) = cmd.spawn() else { return };
                let Some(out) = child.stdout.take() else { return };
                let (poke_tx, poke_rx) = std::sync::mpsc::channel::<()>();
                std::thread::spawn(move || {
                    use std::io::BufRead;
                    for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                        if (line.contains(" sink ") || line.contains(" server")) && poke_tx.send(()).is_err() {
                            return;
                        }
                    }
                });
                while poke_rx.recv().is_ok() {
                    std::thread::sleep(Duration::from_millis(40));
                    while poke_rx.try_recv().is_ok() {}
                    let now = read_sound();
                    if now != last {
                        last = now;
                        if let Some(s) = now {
                            if tx.send(Msg::Sound(s)).is_err() {
                                let _ = child.kill();
                                return;
                            }
                        }
                    }
                }
                // pactl went away (PipeWire restarted): wait and listen again.
                let _ = child.wait();
                std::thread::sleep(Duration::from_secs(2));
            }
        })
        .ok();
}

/// Up or down by `step` (0.05 is 5 %), or mute on and off.
pub fn set_volume(step: Option<f32>) {
    match step {
        Some(s) => crate::desk::run(&["wpctl", "set-volume", "-l", "1.5", "@DEFAULT_AUDIO_SINK@", &format!("{}%{}", (s.abs() * 100.0).round(), if s > 0.0 { "+" } else { "-" })]),
        None => crate::desk::run(&["wpctl", "set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"]),
    };
}

pub enum MediaCmd {
    PlayPause,
    Next,
    Previous,
}

fn cpu_times() -> Option<(u64, u64)> {
    let s = std::fs::read_to_string("/proc/stat").ok()?;
    let line = s.lines().next()?;
    let v: Vec<u64> = line.split_whitespace().skip(1).filter_map(|x| x.parse().ok()).collect();
    let idle = v.get(3)? + v.get(4).unwrap_or(&0);
    Some((v.iter().sum(), idle))
}

fn meminfo() -> (u64, u64) {
    let s = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let get = |k: &str| s.lines().find(|l| l.starts_with(k)).and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0) * 1024;
    let total = get("MemTotal:");
    (total.saturating_sub(get("MemAvailable:")), total)
}

fn net_bytes() -> (u64, u64) {
    let s = std::fs::read_to_string("/proc/net/dev").unwrap_or_default();
    let mut rx = 0;
    let mut tx = 0;
    for l in s.lines().skip(2) {
        let Some((name, rest)) = l.split_once(':') else { continue };
        let name = name.trim();
        if name == "lo" || name.starts_with("veth") || name.starts_with("docker") || name.starts_with("virbr") {
            continue;
        }
        let v: Vec<u64> = rest.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        rx += v.first().copied().unwrap_or(0);
        tx += v.get(8).copied().unwrap_or(0);
    }
    (rx, tx)
}

fn disk(path: &str) -> (u64, u64) {
    let c = std::ffi::CString::new(path).unwrap();
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return (0, 0);
    }
    (s.f_bavail as u64 * s.f_frsize as u64, s.f_blocks as u64 * s.f_frsize as u64)
}

/// Load every two seconds, as on Windows.
pub fn stats(tx: Sender<Msg>) {
    std::thread::Builder::new()
        .name("stats".into())
        .spawn(move || {
            let mut last = cpu_times().unwrap_or((0, 0));
            let mut last_net = (net_bytes(), std::time::Instant::now());
            loop {
                std::thread::sleep(Duration::from_secs(2));
                let now = cpu_times().unwrap_or(last);
                let (dt, di) = (now.0.saturating_sub(last.0), now.1.saturating_sub(last.1));
                last = now;
                let cpu = if dt > 0 { 1.0 - di as f32 / dt as f32 } else { 0.0 };
                let (mem_used, mem_total) = meminfo();
                let (disk_free, disk_total) = disk("/");
                let n = net_bytes();
                let secs = last_net.1.elapsed().as_secs_f64().max(0.1);
                let down = n.0.saturating_sub(last_net.0 .0) as f64 / secs;
                let up = n.1.saturating_sub(last_net.0 .1) as f64 / secs;
                last_net = (n, std::time::Instant::now());
                if tx.send(Msg::Stats(Stats { cpu, mem_used, mem_total, disk_free, disk_total, down, up })).is_err() {
                    return;
                }
            }
        })
        .ok();
}

/// Music: MPRIS players on the session bus. Woken by their signals, never polled.
pub fn media(tx: Sender<Msg>, cmds: Receiver<MediaCmd>) {
    let shared: std::sync::Arc<std::sync::Mutex<Option<String>>> = Default::default();
    let current = shared.clone();
    // Commands go to whichever player the pill shows.
    std::thread::Builder::new()
        .name("media-cmd".into())
        .spawn(move || {
            let Ok(conn) = zbus::blocking::Connection::session() else { return };
            for c in cmds {
                let Some(bus) = current.lock().unwrap().clone() else { continue };
                let m = match c {
                    MediaCmd::PlayPause => "PlayPause",
                    MediaCmd::Next => "Next",
                    MediaCmd::Previous => "Previous",
                };
                let _ = conn.call_method(Some(bus.as_str()), "/org/mpris/MediaPlayer2", Some("org.mpris.MediaPlayer2.Player"), m, &());
            }
        })
        .ok();
    std::thread::Builder::new()
        .name("media".into())
        .spawn(move || {
            let Ok(conn) = zbus::blocking::Connection::session() else { return };
            let rule = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).path("/org/mpris/MediaPlayer2").and_then(|b| b.interface("org.freedesktop.DBus.Properties")).map(|b| b.build());
            let owners = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).sender("org.freedesktop.DBus").and_then(|b| b.member("NameOwnerChanged")).map(|b| b.build());
            let (Ok(rule), Ok(owners)) = (rule, owners) else { return };
            let Ok(mut it) = zbus::blocking::MessageIterator::for_match_rule(rule, &conn, Some(64)) else { return };
            let Ok(it2) = zbus::blocking::MessageIterator::for_match_rule(owners, &conn, Some(64)) else { return };
            // Two streams, one thread each, both just poke the reader.
            let (poke_tx, poke_rx) = std::sync::mpsc::channel::<()>();
            let p2 = poke_tx.clone();
            std::thread::spawn(move || {
                for m in it2.flatten() {
                    let body = m.body();
                    if let Ok((name, _, _)) = body.deserialize::<(String, String, String)>() {
                        if name.starts_with("org.mpris.MediaPlayer2.") && p2.send(()).is_err() {
                            return;
                        }
                    }
                }
            });
            std::thread::spawn(move || {
                while let Some(Ok(_)) = it.next() {
                    if poke_tx.send(()).is_err() {
                        return;
                    }
                }
            });
            let mut last: Option<Track> = None;
            loop {
                let now = read_players(&conn);
                *shared.lock().unwrap() = now.as_ref().map(|t| t.bus.clone());
                if now != last {
                    last = now.clone();
                    if tx.send(Msg::Track(now)).is_err() {
                        return;
                    }
                }
                if poke_rx.recv().is_err() {
                    return;
                }
                // Players send several changes at once; read them together.
                std::thread::sleep(Duration::from_millis(60));
                while poke_rx.try_recv().is_ok() {}
            }
        })
        .ok();
}

fn read_players(conn: &zbus::blocking::Connection) -> Option<Track> {
    let dbus = zbus::blocking::fdo::DBusProxy::new(conn).ok()?;
    let names = dbus.list_names().ok()?;
    let mut best: Option<Track> = None;
    for n in names.iter().map(|n| n.as_str()).filter(|n| n.starts_with("org.mpris.MediaPlayer2.")) {
        // Browsers announce themselves twice, once through Plasma's integration; keep one.
        if n.starts_with("org.mpris.MediaPlayer2.plasma-browser-integration") && best.is_some() {
            continue;
        }
        let Ok(p) = zbus::blocking::Proxy::new(conn, n.to_string(), "/org/mpris/MediaPlayer2", "org.mpris.MediaPlayer2.Player") else { continue };
        let status: String = p.get_property("PlaybackStatus").unwrap_or_default();
        if status == "Stopped" || status.is_empty() {
            continue;
        }
        let meta: std::collections::HashMap<String, zbus::zvariant::OwnedValue> = p.get_property("Metadata").unwrap_or_default();
        let s = |k: &str| meta.get(k).and_then(|v| String::try_from(v.clone()).ok()).unwrap_or_default();
        let artist = meta.get("xesam:artist").and_then(|v| Vec::<String>::try_from(v.clone()).ok()).map(|v| v.join(", ")).unwrap_or_else(|| s("xesam:artist"));
        let title = s("xesam:title");
        if title.is_empty() {
            continue;
        }
        let app =
            zbus::blocking::Proxy::new(conn, n.to_string(), "/org/mpris/MediaPlayer2", "org.mpris.MediaPlayer2").ok().and_then(|p| p.get_property::<String>("DesktopEntry").ok()).unwrap_or_default();
        let t = Track { title, artist, playing: status == "Playing", app, art: local_art(&s("mpris:artUrl")), bus: n.to_string() };
        if best.as_ref().map_or(true, |b| !b.playing && t.playing) {
            best = Some(t);
        }
    }
    best
}

/// Covers from the web are fetched once into the cache, so the pill can show them like local ones.
fn local_art(url: &str) -> String {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return url.to_string();
    }
    let dir = std::env::var_os("XDG_CACHE_HOME").map(std::path::PathBuf::from).unwrap_or_else(|| crate::desk::home().join(".cache")).join("betterbottombar/art");
    let _ = std::fs::create_dir_all(&dir);
    // FNV-1a: a name for the file, nothing more.
    let h = url.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    let path = dir.join(format!("{h:016x}"));
    if !path.exists() {
        let tmp = path.with_extension("part");
        let ok = crate::desk::command("curl").args(["-sfL", "--max-time", "6", "--max-filesize", "4000000", "-o"]).arg(&tmp).arg(url).status().is_ok_and(|s| s.success());
        if !ok || std::fs::rename(&tmp, &path).is_err() {
            let _ = std::fs::remove_file(&tmp);
            return String::new();
        }
    }
    format!("file://{}", path.display())
}
