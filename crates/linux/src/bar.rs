//! The islands, measured and turned into things to draw.

use crate::desk::Icons;
use crate::outline::{form_of, Outline};
use crate::paint::{Fonts, Painter};
use crate::sources::{Stats, Track};
use bbb_core::color::{Color, Palette};
use bbb_core::config::{Config, Island};
use bbb_core::date::{clock, minutes, Date};
use bbb_core::{rect, Rect};
use std::rc::Rc;
use tiny_skia::Pixmap;

pub const H: f32 = 40.0;
pub const PILL_H: f32 = 46.0;
pub const SLOT: f32 = 42.0;
/// The least an app gets on a bar that is full.
pub const TIGHT: f32 = 33.0;
pub const MARGIN: f32 = 8.0;
/// Room above the strip for icons that grow under the pointer.
pub const HEADROOM: f32 = 22.0;
pub const ICON: f32 = 26.0;
/// How high a starting app bounces; with an icon grown under the pointer it still fits the headroom.
pub const BOUNCE: f32 = 20.0;

pub mod g {
    pub const MEMORY: char = '\u{F035B}';
    pub const CPU: char = '\u{F0EE0}';
    pub const DISK: char = '\u{F02CA}';
    pub const PLAY: char = '\u{F040A}';
    pub const PAUSE: char = '\u{F03E4}';
    pub const ALERT: char = '\u{F0026}';
    pub const MORE: char = '\u{F01D8}';
    pub const VOLUME: [char; 3] = ['\u{F057F}', '\u{F0580}', '\u{F057E}'];
    pub const MUTE: char = '\u{F075F}';
}

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    None,
    Start,
    App(String),
    PlayPause,
    Mute,
    More,
    /// A folder, or `trash:/`.
    Open(String),
    /// A part of a plugin; whether it takes clicks and scrolling.
    Plugin {
        id: String,
        part: String,
    },
}

#[derive(Clone, Debug)]
pub struct Spot {
    pub r: Rect,
    pub key: String,
    pub act: Act,
    pub radius: f32,
    /// Something the island draws itself under the pointer (a glow); apps grow instead.
    pub glow: bool,
}

pub enum Draw {
    Icon(Rc<Pixmap>, Option<Rc<Pixmap>>),
    Letter(String),
    Mark,
    Dot(Color),
}

pub struct Sprite {
    pub key: String,
    pub r: Rect,
    pub draw: Draw,
    pub magnify: bool,
}

pub enum Cmd {
    Text {
        s: String,
        r: Rect,
        size: f32,
        weight: u16,
        c: Color,
    },
    Glyph {
        g: char,
        r: Rect,
        size: f32,
        c: Color,
    },
    Ring {
        cx: f32,
        cy: f32,
        r: f32,
        w: f32,
        v: f32,
        c: Color,
        track: Color,
    },
    Chart {
        r: Rect,
        values: Vec<f32>,
        c: Color,
    },
    Fill {
        r: Rect,
        radius: f32,
        c: Color,
    },
    /// Behind a button that is on, in the form of its bubble.
    Lit {
        r: Rect,
        c: Color,
    },
    Circle {
        cx: f32,
        cy: f32,
        r: f32,
        c: Color,
    },
    Cover {
        img: Rc<Pixmap>,
        r: Rect,
        radius: f32,
    },
}

#[derive(Default)]
pub struct Built {
    pub w: f32,
    pub h: f32,
    pub cmds: Vec<Cmd>,
    pub spots: Vec<Spot>,
    pub sprites: Vec<Sprite>,
    /// The outline, in the island's own units.
    pub form: Option<Outline>,
    /// What a moulding adds above and below.
    pub frame: f32,
}

impl Built {
    pub fn outline(&self) -> Outline {
        self.form.unwrap_or(Outline::from(self.h / 2.0))
    }
    pub fn full(&self) -> f32 {
        self.h + 2.0 * self.frame
    }
    /// Widen or narrow the island without changing its height. Icons stay square.
    pub fn stretch_x(&mut self, sx: f32) {
        if (sx - 1.0).abs() < 1e-4 {
            return;
        }
        self.w *= sx;
        let rx = |r: &mut Rect| {
            r.x *= sx;
            r.w *= sx;
        };
        for c in &mut self.cmds {
            match c {
                Cmd::Text { r, .. } | Cmd::Glyph { r, .. } | Cmd::Chart { r, .. } | Cmd::Fill { r, .. } | Cmd::Lit { r, .. } | Cmd::Cover { r, .. } => rx(r),
                Cmd::Ring { cx, .. } | Cmd::Circle { cx, .. } => *cx *= sx,
            }
        }
        for s in &mut self.spots {
            rx(&mut s.r);
        }
        for s in &mut self.sprites {
            let cx = s.r.cx();
            s.r.x = cx * sx - s.r.w / 2.0;
        }
    }
}

pub struct Task {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub windows: Vec<String>,
    pub active: bool,
    pub alert: bool,
}

/// What the islands read.
pub struct View<'a> {
    pub cfg: &'a Config,
    pub pal: Palette,
    pub stats: &'a Stats,
    pub sound: Option<crate::sources::Sound>,
    pub cpu: &'a [f32],
    pub track: Option<&'a Track>,
    pub tasks: &'a [Task],
    /// Which of them there is room for.
    pub apps_shown: &'a [usize],
    /// How much room each gets.
    pub slot: f32,
    /// One row, or two when the apps do not fit and that option is on.
    pub apps_rows: u32,
    pub local: i64,
    pub name: &'a str,
    /// The icon of the app that plays, from its `.desktop` file.
    pub player_icon: &'a str,
    pub plugins: &'a crate::plugs::Plugs,
    pub installed: &'a crate::desk::Apps,
}

struct Flow<'a> {
    /// Buffer pixels in a bar unit: text is drawn at whole pixel sizes, so it is measured at them.
    k: f32,
    fonts: &'a mut Fonts,
    out: Built,
    x: f32,
    h: f32,
}

impl Flow<'_> {
    fn measure(&mut self, s: &str, size: f32, weight: u16) -> f32 {
        self.fonts.measure(s, (size * self.k).round(), weight).0 / self.k
    }
    fn gap(&mut self, w: f32) {
        self.x += w;
    }
    fn slot(&mut self, w: f32) -> Rect {
        let r = rect(self.x, 0.0, w, self.h);
        self.x += w;
        r
    }
    fn text(&mut self, s: &str, size: f32, weight: u16, c: Color) {
        self.sized(s, s, size, weight, c)
    }
    /// Text in the room `like` would take, so the island does not twitch with every digit.
    fn sized(&mut self, s: &str, like: &str, size: f32, weight: u16, c: Color) {
        let w = self.measure(s, size, weight).max(self.measure(like, size, weight)).ceil() + 1.0;
        let r = self.slot(w);
        self.out.cmds.push(Cmd::Text { s: s.into(), r, size, weight, c });
    }
    fn glyph(&mut self, g: char, size: f32, c: Color) {
        let r = self.slot(size + 2.0);
        self.out.cmds.push(Cmd::Glyph { g, r, size, c });
    }
    fn spot(&mut self, r: Rect, key: &str, act: Act, radius: f32) {
        self.out.spots.push(Spot { r, key: key.into(), act, radius, glow: true });
    }
}

pub fn percent(v: f32) -> String {
    format!("{}%", (v.clamp(0.0, 1.0) * 100.0).round() as u32)
}
pub fn bytes(n: u64) -> String {
    let n = n as f64;
    let (v, u) = match n {
        n if n >= 1e12 => (n / 1099511627776.0, "TB"),
        n if n >= 1e9 => (n / 1073741824.0, "GB"),
        n if n >= 1e6 => (n / 1048576.0, "MB"),
        _ => (n / 1024.0, "KB"),
    };
    if v >= 100.0 || u == "KB" {
        format!("{v:.0} {u}")
    } else {
        format!("{v:.1} {u}")
    }
}
fn speed(v: f64) -> String {
    format!("{}/s", bytes(v as u64))
}
fn load_color(c: &Palette, v: f32) -> Color {
    if v > 0.92 {
        c.bad
    } else if v > 0.8 {
        c.warn
    } else {
        c.accent
    }
}
fn gauge(f: &mut Flow, c: &Palette, v: f32, g: char) {
    let r = f.slot(24.0);
    f.out.cmds.push(Cmd::Ring { cx: r.cx(), cy: r.cy(), r: 11.0, w: 2.4, v, c: load_color(c, v), track: c.track });
    f.out.cmds.push(Cmd::Glyph { g, r, size: 10.0, c: c.dim });
}

pub fn greeting(v: &View) -> String {
    let hello = match minutes(v.local) / 60 {
        5..=11 => "Good morning",
        12..=17 => "Good afternoon",
        18..=22 => "Good evening",
        _ => "Good night",
    };
    let name = if v.cfg.general.name.is_empty() { v.name } else { &v.cfg.general.name };
    if name.is_empty() {
        hello.into()
    } else {
        format!("{hello}, {name}")
    }
}

pub fn h24(cfg: &Config) -> bool {
    match cfg.general.clock {
        bbb_core::config::Clock::H24 => true,
        bbb_core::config::Clock::H12 => false,
        _ => {
            let l = std::env::var("LC_TIME").or_else(|_| std::env::var("LANG")).unwrap_or_default();
            !(l.starts_with("en_US") || l.starts_with("en_CA") || l.starts_with("en_AU") || l.starts_with("en_PH") || l.starts_with("en_IN"))
        }
    }
}

/// Room above the strip so a grown or bouncing icon is not cut off.
pub fn headroom(magnify: bool, magnified: f32) -> f32 {
    let grow = if magnify { magnified.clamp(1.0, 2.0) } else { 1.0 };
    (BOUNCE + (grow - 1.0) * ICON / 2.0 + 2.0).max(HEADROOM)
}

/// An island's height before its own size. Apps take a second row when `rows` is 2.
pub fn base_h(i: Island, rows: u32) -> f32 {
    if i == Island::Pill {
        PILL_H
    } else if i == Island::Apps {
        H * rows.max(1) as f32
    } else {
        H
    }
}

pub fn build(v: &View, fonts: &mut Fonts, icons: &mut Icons, k: f32, i: Island) -> Built {
    let h = base_h(i, v.apps_rows);
    let mut f = Flow { k, fonts, out: Built { h, ..Default::default() }, x: 0.0, h };
    let frame = crate::theme::frame(v.cfg);
    let form = Outline::new(form_of(v.cfg, i.key()), v.cfg.bar.corner, h + 2.0 * frame, 1.0);
    let pad = form.pad(h + 2.0 * frame) + frame;
    f.gap(pad);
    let c = v.pal;
    match i {
        Island::Pill => pill(&mut f, v, icons, k),
        Island::Plugin(_) => {
            f.gap(6.0);
            parts(&mut f, v, i.plugin_id().unwrap_or_default(), icons, k);
            f.gap(6.0);
        }
        Island::Apps => apps(&mut f, v, icons, k),
        Island::Status => {
            let day = Date::of(v.local);
            f.gap(6.0);
            if let Some(s) = v.sound {
                let from = f.x;
                f.gap(9.0);
                let glyph = match s.volume {
                    _ if s.muted => g::MUTE,
                    x if x < 0.34 => g::VOLUME[0],
                    x if x < 0.67 => g::VOLUME[1],
                    _ => g::VOLUME[2],
                };
                f.glyph(glyph, 16.0, if s.muted { c.dim } else { c.text });
                f.gap(5.0);
                let p = format!("{}%", (s.volume * 100.0).round() as u32);
                f.sized(&p, "100%", 12.5, 400, if s.muted { c.faint } else { c.dim });
                f.gap(9.0);
                let r = rect(from, 4.0, f.x - from, f.h - 8.0);
                f.spot(r, "volume", Act::Mute, 16.0);
            }
            let from = f.x;
            f.gap(9.0);
            f.text(&format!("{} {}", day.weekday_short(), day.d), 13.0, 400, c.dim);
            f.gap(7.0);
            let h24 = h24(v.cfg);
            f.sized(&clock(minutes(v.local), h24), &clock(20 * 60 + 48, h24), 13.5, 600, c.text);
            f.gap(9.0);
            let r = rect(from, 4.0, f.x - from, f.h - 8.0);
            f.spot(r, "clock", Act::None, 16.0);
            f.gap(6.0);
        }
        _ => {
            f.gap(10.0);
            let s = v.stats;
            match i {
                Island::Memory => {
                    let u = if s.mem_total > 0 { s.mem_used as f32 / s.mem_total as f32 } else { 0.0 };
                    gauge(&mut f, &c, u, g::MEMORY);
                    f.gap(8.0);
                    f.sized(&percent(u), "88%", 13.0, 600, c.text);
                    f.gap(6.0);
                    f.sized(&bytes(s.mem_used), &bytes(s.mem_total), 12.5, 400, c.dim);
                }
                Island::Cpu => {
                    f.glyph(g::CPU, 15.0, c.dim);
                    f.gap(7.0);
                    f.sized(&percent(s.cpu), "88%", 13.0, 600, c.text);
                    f.gap(8.0);
                    let r = f.slot(52.0);
                    let mut values: Vec<f32> = v.cpu.to_vec();
                    while values.len() < 30 {
                        values.insert(0, 0.0);
                    }
                    let values = values[values.len() - 30..].to_vec();
                    f.out.cmds.push(Cmd::Chart { r: rect(r.x, 11.0, r.w, r.h - 22.0), values, c: load_color(&c, s.cpu) });
                }
                Island::Disk => {
                    let u = if s.disk_total > 0 { 1.0 - s.disk_free as f32 / s.disk_total as f32 } else { 0.0 };
                    gauge(&mut f, &c, u, g::DISK);
                    f.gap(8.0);
                    f.text(&bytes(s.disk_free), 13.0, 600, c.text);
                    f.gap(5.0);
                    f.text("free", 12.5, 400, c.dim);
                }
                Island::Network => {
                    for (glyph, val) in [('↓', s.down), ('↑', s.up)] {
                        f.text(&glyph.to_string(), 13.0, 600, c.accent);
                        f.gap(4.0);
                        f.sized(&speed(val), "88.8 MB/s", 12.5, 400, c.text);
                        f.gap(if glyph == '↓' { 8.0 } else { 0.0 });
                    }
                }
                _ => {}
            }
            f.gap(14.0);
        }
    }
    // Plugins that were put in here rather than in an island of their own.
    let guests: Vec<&String> = v.cfg.bar.inside.iter().filter(|(id, at)| at.as_str() == i.key() && v.plugins.visible(id)).map(|(id, _)| id).collect();
    if !guests.is_empty() {
        f.gap(match i {
            Island::Pill | Island::Status | Island::Apps => -2.0,
            _ => -8.0,
        });
        for id in guests {
            parts(&mut f, v, id, icons, k);
        }
        f.gap(6.0);
    }
    f.gap(pad);
    let mut out = f.out;
    out.form = Some(form);
    out.frame = frame;
    out.w = f.x.ceil();
    out
}

/// What a plugin shows: its parts one after the other, each a button if it takes clicks.
fn parts(f: &mut Flow, v: &View, id: &str, icons: &mut Icons, k: f32) {
    use bbb_plugins::Tone;
    let c = v.pal;
    let short = |s: &str| if s.chars().count() > 26 { s.chars().take(25).collect::<String>() + "…" } else { s.to_string() };
    let list = v.plugins.shown.get(id).map(|s| s.parts.as_slice()).unwrap_or_default();
    if list.is_empty() {
        // It has nothing to show because something is wrong; its menu says what.
        let from = f.x;
        f.gap(9.0);
        f.glyph(g::ALERT, 15.0, c.warn);
        f.gap(5.0);
        f.text(&short(&v.plugins.lib.name(id)), 12.5, 400, c.dim);
        f.gap(9.0);
        let r = rect(from, 4.0, f.x - from, f.h - 8.0);
        return f.spot(r, &format!("plugin:{id}/"), Act::Plugin { id: id.into(), part: String::new() }, 16.0);
    }
    if v.plugins.problems.contains_key(id) {
        // It still shows what it last knew, with a sign that something is wrong; its menu tells what.
        f.gap(6.0);
        f.glyph(g::ALERT, 13.0, c.warn);
        f.gap(-4.0);
    }
    for p in list {
        let color = match p.tone {
            Tone::Normal if p.on => c.accent,
            Tone::Normal => c.text,
            Tone::Dim => c.dim,
            Tone::Accent => c.accent,
            Tone::Good => c.good,
            Tone::Warn => c.warn,
            Tone::Bad => c.bad,
        };
        let from = f.x;
        let at = f.out.cmds.len();
        f.gap(8.0);
        let glyph = bbb_plugins::icon(&p.icon);
        let picture = v.installed.all.get(&p.app).and_then(|a| icons.get(&a.icon, (24.0 * k).round() as u32));
        let mut drawn = true;
        if let Some(ring) = p.ring {
            let r = f.slot(24.0);
            f.out.cmds.push(Cmd::Ring { cx: r.cx(), cy: r.cy(), r: 11.0, w: 2.4, v: ring, c: if p.tone == Tone::Normal { c.accent } else { color }, track: c.track });
            if let Some(g) = glyph {
                f.out.cmds.push(Cmd::Glyph { g, r, size: 11.0, c: c.dim });
            }
        } else if let Some(img) = picture {
            let r = f.slot(24.0).center(24.0, 24.0);
            f.out.cmds.push(Cmd::Cover { img, r, radius: 0.0 });
        } else if let Some(g) = glyph {
            f.glyph(g, 17.0, color);
        } else {
            drawn = false;
        }
        if !p.text.is_empty() {
            f.gap(if drawn { 6.0 } else { 1.0 });
            f.sized(&short(&p.text), &p.like, 13.0, 500, if p.on || p.tone == Tone::Normal { c.text } else { color });
            drawn = true;
        }
        if !p.note.is_empty() {
            f.gap(if drawn { 5.0 } else { 1.0 });
            f.text(&short(&p.note), 12.5, 400, c.dim);
            drawn = true;
        }
        if p.chart.len() > 1 {
            f.gap(if drawn { 7.0 } else { 1.0 });
            let r = f.slot(52.0);
            f.out.cmds.push(Cmd::Chart { r: rect(r.x, 11.0, r.w, r.h - 22.0), values: p.chart.clone(), c: if p.tone == Tone::Normal { c.accent } else { color } });
        }
        f.gap(8.0);
        let r = rect(from, (f.h - 32.0) / 2.0, f.x - from, 32.0);
        if p.on {
            f.out.cmds.insert(at, Cmd::Lit { r: r.inset(1.0, 1.0), c: c.accent.alpha(0.2) });
        }
        f.out.spots.push(Spot { r, key: format!("plugin:{id}/{}", p.id), act: Act::Plugin { id: id.into(), part: p.id.clone() }, radius: 16.0, glow: p.clicks });
    }
}

fn pill(f: &mut Flow, v: &View, icons: &mut Icons, k: f32) {
    let c = v.pal;
    match v.track {
        Some(t) => {
            f.gap(8.0);
            let r = f.slot(30.0).center(30.0, 30.0);
            let px = (30.0 * k).round() as u32;
            let pic = art(&t.art).or_else(|| icons.get(v.player_icon, px)).or_else(|| icons.get(&t.app, px)).or_else(|| icons.get(&t.app.to_lowercase(), px));
            match pic {
                Some(img) => f.out.cmds.push(Cmd::Cover { img, r, radius: 9.0 }),
                None => f.out.cmds.push(Cmd::Fill { r, radius: 9.0, c: c.track }),
            }
            f.gap(10.0);
            let w = f.measure(&t.title, 13.0, 600).max(f.measure(&t.artist, 11.5, 400)).ceil() + 2.0;
            let tw = w.clamp(60.0, 360.0);
            let r = f.slot(tw);
            let title = cut(f, &t.title, 13.0, 600, tw);
            let artist = cut(f, &t.artist, 11.5, 400, tw);
            f.out.cmds.push(Cmd::Text { s: title, r: rect(r.x, 6.0, r.w, 18.0), size: 13.0, weight: 600, c: c.text });
            f.out.cmds.push(Cmd::Text { s: artist, r: rect(r.x, 23.0, r.w, 16.0), size: 11.5, weight: 400, c: c.dim });
            f.gap(8.0);
            let r = f.slot(30.0);
            f.out.cmds.push(Cmd::Glyph { g: if t.playing { g::PAUSE } else { g::PLAY }, r, size: 17.0, c: c.text });
            f.spot(r.center(30.0, 30.0), "pill:play", Act::PlayPause, 15.0);
            f.gap(8.0);
        }
        None => {
            f.gap(18.0);
            let r = f.slot(8.0);
            f.out.cmds.push(Cmd::Circle { cx: r.cx(), cy: r.cy(), r: 3.5, c: c.accent });
            f.gap(9.0);
            let s = greeting(v);
            f.text(&s, 13.5, 600, c.text);
            f.gap(20.0);
        }
    }
}

/// Album art the player keeps on disk. Pictures from the web are left for later.
fn art(url: &str) -> Option<Rc<Pixmap>> {
    let p = url.strip_prefix("file://")?;
    thread_local!(static LAST: std::cell::RefCell<Option<(String, Option<Rc<Pixmap>>)>> = const { std::cell::RefCell::new(None) });
    LAST.with(|l| {
        if let Some((u, img)) = &*l.borrow() {
            if u == url {
                return img.clone();
            }
        }
        let img = decode(p).map(Rc::new);
        *l.borrow_mut() = Some((url.to_string(), img.clone()));
        img
    })
}

/// Any picture `image` reads, as a premultiplied pixmap no larger than the pill needs.
fn decode(path: &str) -> Option<Pixmap> {
    let img = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.decode().ok()?;
    let img = img.thumbnail(128, 128).to_rgba8();
    let (w, h) = img.dimensions();
    let mut pm = Pixmap::new(w, h)?;
    for (d, s) in pm.data_mut().chunks_exact_mut(4).zip(img.as_raw().chunks_exact(4)) {
        let a = s[3] as u32;
        d[0] = (s[0] as u32 * a / 255) as u8;
        d[1] = (s[1] as u32 * a / 255) as u8;
        d[2] = (s[2] as u32 * a / 255) as u8;
        d[3] = s[3];
    }
    Some(pm)
}

/// Text cut with an ellipsis where it would leave its room.
fn cut(f: &mut Flow, s: &str, size: f32, weight: u16, w: f32) -> String {
    if f.measure(s, size, weight) <= w {
        return s.to_string();
    }
    let mut t: String = s.chars().collect();
    while !t.is_empty() && f.measure(&format!("{t}…"), size, weight) > w {
        t.pop();
    }
    format!("{}…", t.trim_end())
}

fn apps(f: &mut Flow, v: &View, icons: &mut Icons, k: f32) {
    let c = v.pal;
    let rows = v.apps_rows.max(1) as usize;
    let more = v.apps_shown.len() < v.tasks.len();
    let n = 1 + v.apps_shown.len() + more as usize;
    let cols = n.div_ceil(rows);
    let row_h = f.h / rows as f32;
    f.gap(5.0);
    let x0 = f.x;
    let cell = |i: usize| {
        let (col, row) = (i % cols, i / cols);
        rect(x0 + col as f32 * v.slot, row as f32 * row_h, v.slot, row_h)
    };
    let place_start = |f: &mut Flow, icons: &mut Icons, r: Rect| {
        let a = r.center(36f32.min(v.slot), 32.0);
        let mut logo = |px: f32| icons.logo(v.cfg.bar.icons.get("start")?, px.round() as u32, c.text, c.accent);
        let draw = logo(ICON * k).map_or(Draw::Mark, |img| Draw::Icon(img, logo(ICON * k * 1.3)));
        f.out.sprites.push(Sprite { key: "start".into(), r: a.center(ICON, ICON), draw, magnify: true });
        f.out.spots.push(Spot { r: a, key: "start".into(), act: Act::Start, radius: 11.0, glow: false });
    };
    place_start(f, icons, cell(0));
    for (i, t) in v.apps_shown.iter().filter_map(|n| v.tasks.get(*n)).enumerate() {
        let r = cell(i + 1);
        f.out.spots.push(Spot { r: r.center(38f32.min(v.slot), 34.0), key: t.id.clone(), act: Act::App(t.id.clone()), radius: 11.0, glow: false });
        let icon = rect(r.cx() - ICON / 2.0, r.cy() - ICON / 2.0 - 1.0, ICON, ICON);
        // At the size it sits at, so at rest it is only copied; it grows from a larger one.
        let draw = match icons.get(&t.icon, (ICON * k).round() as u32) {
            Some(img) => Draw::Icon(img, icons.get(&t.icon, (ICON * k * 1.3).round() as u32)),
            None => Draw::Letter(t.name.clone()),
        };
        f.out.sprites.push(Sprite { key: t.id.clone(), r: icon, draw, magnify: true });
        if !t.windows.is_empty() {
            let w = if t.active {
                16.0
            } else if t.windows.len() > 1 {
                9.0
            } else {
                4.0
            };
            let col = if t.alert {
                c.warn
            } else if t.active {
                c.accent
            } else {
                c.faint
            };
            f.out.sprites.push(Sprite {
                key: format!("dot:{}", t.id),
                r: rect(r.cx() - w / 2.0, r.bottom() - if crate::theme::frame(v.cfg) > 0.0 { 8.0 } else { 6.0 }, w, 3.4),
                draw: Draw::Dot(col),
                magnify: false,
            });
        }
    }
    if more {
        let r = cell(n - 1);
        let alert = v.tasks.iter().enumerate().any(|(n, t)| t.alert && !v.apps_shown.contains(&n));
        f.out.cmds.push(Cmd::Glyph { g: g::MORE, r, size: 16.0, c: if alert { c.warn } else { c.dim } });
        f.spot(r.center(36f32.min(v.slot), 32.0), "more", Act::More, 11.0);
    }
    f.x = x0 + cols as f32 * v.slot;
    f.gap(5.0);
}

/// Paints what an island built, in its own coordinates.
pub fn paint(p: &mut Painter, b: &Built, at: (f32, f32)) {
    let o = |r: Rect| rect(r.x + at.0, r.y + at.1, r.w, r.h);
    for c in &b.cmds {
        match c {
            Cmd::Text { s, r, size, weight, c } => p.text(s, o(*r), *size, *weight, *c, 0.0),
            Cmd::Glyph { g, r, size, c } => p.glyph(*g, o(*r), *size, *c),
            Cmd::Ring { cx, cy, r, w, v, c, track } => p.ring(cx + at.0, cy + at.1, *r, *w, *v, *c, *track),
            Cmd::Chart { r, values, c } => p.chart(o(*r), values, 1.6, *c),
            Cmd::Fill { r, radius, c } => p.fill(o(*r), *radius, *c),
            Cmd::Lit { r, c } => p.fill_form(o(*r), b.outline().inner(b.full(), r.h), *c),
            Cmd::Circle { cx, cy, r, c } => p.circle(cx + at.0, cy + at.1, *r, *c),
            Cmd::Cover { img, r, radius } => p.cover(img, o(*r), *radius),
        }
    }
}

/// The bar's own mark: bubbles of two sizes, two rows of them.
pub fn mark(p: &mut Painter, r: Rect, c: &Palette) {
    let (d, gap) = (r.h * 0.33, r.h * 0.08);
    let (wide, soft) = (r.h * 0.47, c.accent.mix(c.text, 0.55));
    let (x, y) = (r.cx() - (d + gap + wide) / 2.0, r.cy() - d - gap / 2.0);
    p.fill(rect(x, y, d, d), d / 2.0, soft);
    p.fill(rect(x + d + gap, y, wide, d), d / 2.0, c.accent);
    p.fill(rect(x, y + d + gap, wide, d), d / 2.0, c.accent);
    p.fill(rect(x + wide + gap, y + d + gap, d, d), d / 2.0, soft);
}
