//! Menus: an xdg popup on the bar's layer surface, so KWin places it, keeps it on screen and closes it
//! when the pointer clicks elsewhere. What it holds is built by `App::menu_for`.

use crate::outline::Outline;
use crate::paint::{Fonts, Painter};
use crate::theme::Part;
use crate::trim::Trim;
use bbb_core::color::{Color, Palette};
use bbb_core::config::{BarStyle, Colours, Form, Island, Rgb, Theme};
use bbb_core::{rect, Rect};
use smithay_client_toolkit::shell::xdg::popup::Popup;
use smithay_client_toolkit::shm::slot::SlotPool;
use std::time::Instant;
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1;

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Launch(String),
    NewWindow(String),
    Exec(String),
    Activate(String),
    Close(String),
    CloseAll(String),
    /// Ends the app's processes at once; what was not saved is lost.
    Kill(String),
    Pin(String),
    /// Asks which apps are pinned, out of all that are installed.
    PickApps,
    Unpin(String),
    PlayPause,
    Next,
    Previous,
    /// The whole bar, or one island, by a step (+0.05 or -0.05).
    Size(Option<Island>, f32),
    /// One island's height, by a step.
    Height(Island, f32),
    /// One island's length, by a step.
    Length(Island, f32),
    Gap(f32),
    /// The outline of one bubble or of all of them; none gives one back what the others have.
    Shape(Option<Island>, Option<Form>),
    /// How much of their corners is rounded or cut away, by a step.
    Corner(f32),
    /// How solid the glass is, by a step.
    Tint(f32),
    /// An island one place to the left (-1) or right (1).
    Move(Island, i32),
    ResetSizes,
    /// Every island back to 100% height and length.
    ResetIslands,
    Show(Island),
    Style(BarStyle),
    Magnify,
    /// How large island icons grow under the pointer, by a step.
    Magnified(f32),
    Reserve,
    /// See open windows. Off unless asked.
    WatchWindows,
    /// Stack apps into two rows when they do not fit in one.
    TwoRows,
    Theme(Theme),
    /// Lights that run around each island's edge.
    EdgeLights(bbb_core::config::Rgb),
    /// How fast those lights move, by a step.
    EdgeSpeed(f32),
    /// Asks for a colour of the custom theme.
    Colour(Part),
    /// All four at once; `true` if they were put together by hand.
    Colours(Colours, bool),
    Settings(Option<Island>),
    /// The page of monitors, and what is chosen there, by connector.
    Monitors,
    Monitor(String),
    OnlyMonitor(String),
    AllMonitors,
    /// Another page of the menu, in place of this one.
    Go(Page),
    /// An icon or a file as the start button's picture; none for the bar's own mark.
    Logo(Option<String>),
    /// Asks for one, among the icons or the files.
    LogoIcon,
    LogoFile,
    /// Something a plugin put in its menu.
    PluginMenu(String, String),
    PluginOff(String),
    /// Read what it may do and agreed.
    PluginAllow(String),
    PluginRemove(String),
    /// Puts it in another island, or in one of its own.
    PluginInside(String, Option<Island>),
    PluginAsk(String, String),
    PluginSet(String, String, serde_json::Value),
    PluginGet(String),
    PluginFolder(String),
    PluginMake,
    EditConfig,
    SystemSettings,
    Restart,
    Quit,
    Lock,
    Sleep,
    LogOut,
    Reboot,
    PowerOff,
}

#[derive(Clone, Debug)]
pub enum Item {
    Head(String),
    Line,
    Row {
        label: String,
        check: Option<bool>,
        act: Do,
        keep: bool,
    },
    /// A row in running rainbow light.
    Lit {
        label: String,
        act: Do,
    },
    /// A value with a button on either side of it.
    Step {
        label: String,
        value: String,
        less: Do,
        more: Do,
        arrows: bool,
    },
    /// One of a few, side by side.
    Choice {
        label: String,
        of: Vec<(String, bool, Do)>,
    },
    /// A form to choose, with a picture of it.
    Form {
        label: String,
        form: Form,
        corner: f32,
        on: bool,
        act: Do,
    },
    /// Colours to choose, shown as dots, with a word about them.
    Dots {
        label: String,
        of: Vec<Color>,
        value: String,
        on: bool,
        act: Do,
        keep: bool,
    },
    /// A line to read; `true` for one that deserves a second look.
    Note(String, bool),
    /// Something on offer: an icon, its name, a line or two about it and a button.
    Card {
        icon: char,
        title: String,
        text: Vec<String>,
        button: Option<(String, Do)>,
        act: Do,
    },
}

/// Words broken into lines of about `n` letters.
pub fn wrap(s: &str, n: usize, most: usize) -> Vec<String> {
    let mut v: Vec<String> = vec![String::new()];
    for w in s.split_whitespace() {
        let last = v.last_mut().unwrap();
        if !last.is_empty() && last.chars().count() + 1 + w.chars().count() > n {
            v.push(w.to_string());
        } else {
            if !last.is_empty() {
                last.push(' ');
            }
            last.push_str(w);
        }
    }
    if v.len() > most {
        v.truncate(most);
        v.last_mut().unwrap().push('…');
    }
    v.retain(|l| !l.is_empty());
    v
}
pub fn notes(v: &mut Vec<Item>, s: &str, warn: bool) {
    v.extend(wrap(s, 52, 6).into_iter().map(|l| Item::Note(l, warn)));
}
/// A row that leads to another page.
pub fn go(label: impl Into<String>, p: Page) -> Item {
    row(label, Do::Go(p))
}

pub fn row(label: impl Into<String>, act: Do) -> Item {
    Item::Row { label: label.into(), check: None, act, keep: false }
}
pub fn check(label: impl Into<String>, on: bool, act: Do) -> Item {
    Item::Row { label: label.into(), check: Some(on), act, keep: true }
}
pub fn step(label: impl Into<String>, value: impl Into<String>, less: Do, more: Do) -> Item {
    Item::Step { label: label.into(), value: value.into(), less, more, arrows: false }
}

/// Something in the menu that takes a click.
#[derive(Clone, Debug)]
pub struct Zone {
    pub r: Rect,
    pub act: Do,
    /// The menu stays open, so it can be clicked again.
    pub keep: bool,
}

const PAD: f32 = 6.0;
const ROW: f32 = 28.0;
const HEAD: f32 = 24.0;
const BUTTON: f32 = 26.0;
const VALUE: f32 = 48.0;
const LINE: f32 = 9.0;
const NOTE: f32 = 19.0;
const CARD: f32 = 40.0;
const CARD_LINE: f32 = 16.0;
const RADIUS: f32 = 14.0;
const DOT: f32 = 19.0;
const CHECK: char = '\u{F012C}';

/// Pages of settings show what they change, so they are filled anew after each click.
#[derive(Clone, Debug, PartialEq)]
pub enum Page {
    Other,
    /// The picture on the start button.
    Logo,
    /// The colours of the custom theme.
    Theme,
    /// The lights that run around the islands.
    Lights,
    /// The form of the bubbles: all of them, or (`true`) only the one the menu was opened on.
    Shape(bool),
    /// What an app's icon offers; Alt changes it while it is open.
    App(String),
    Settings,
    Monitors,
    Plugins,
    /// One plugin: on or off, where it is, its settings.
    Plugin(String),
    /// What it may do, to agree to.
    Allow(String),
    Place(String),
    Remove(String),
    /// The marketplace, a few at a time.
    Market(usize),
}

pub struct Menu {
    pub popup: Popup,
    pub effect: Option<ExtBackgroundEffectSurfaceV1>,
    pub items: Vec<Item>,
    /// What can be clicked, in menu units.
    pub zones: Vec<Zone>,
    pub size: (f32, f32),
    pub scale: i32,
    pub zoom: f32,
    pub pool: Option<SlotPool>,
    pub hover: Option<usize>,
    pub opened: Instant,
    pub configured: bool,
    pub dirty: bool,
    /// The menu without its running light, while nothing but that changes.
    pub still: Option<tiny_skia::Pixmap>,
    /// When that light was last painted.
    pub lit: Instant,
    /// Which island it was opened on, so its settings can be rebuilt in place.
    pub island: Option<Island>,
    pub page: Page,
}

/// Width and height in menu units for these items.
pub fn measure(items: &[Item], fonts: &mut Fonts) -> (f32, f32) {
    let mut w: f32 = 200.0;
    let mut h = PAD * 2.0;
    for i in items {
        match i {
            Item::Head(s) => {
                w = w.max(fonts.measure(s, 12.0, 600).0 + 28.0);
                h += HEAD;
            }
            Item::Line => h += LINE,
            Item::Row { label, .. } | Item::Lit { label, .. } => {
                w = w.max(fonts.measure(label, 13.0, 400).0 + 64.0);
                h += ROW;
            }
            Item::Dots { label, of, value, .. } => {
                let more = fonts.measure(value, 12.5, 500).0 + of.len() as f32 * DOT + 20.0;
                w = w.max(fonts.measure(label, 13.0, 400).0 + 64.0 + more);
                h += ROW;
            }
            Item::Form { label, .. } => {
                w = w.max(fonts.measure(label, 13.0, 400).0 + 108.0);
                h += ROW;
            }
            Item::Step { label, .. } => {
                w = w.max(fonts.measure(label, 13.0, 400).0 + 64.0 + BUTTON * 2.0 + VALUE);
                h += ROW;
            }
            Item::Choice { label, of } => {
                let all: f32 = of.iter().map(|o| choice_w(&o.0, fonts)).sum();
                w = w.max(fonts.measure(label, 13.0, 400).0 + 64.0 + all);
                h += ROW;
            }
            Item::Note(s, _) => {
                w = w.max(fonts.measure(s, 12.5, 400).0 + 40.0);
                h += NOTE;
            }
            Item::Card { title, text, button, .. } => {
                let b = button.as_ref().map_or(0.0, |b| choice_w(&b.0, fonts) + 14.0);
                let head = fonts.measure(title, 13.0, 600).0;
                let t = text.iter().map(|t| fonts.measure(t, 12.0, 400).0).fold(head, f32::max);
                w = w.max(t + 76.0 + b);
                h += card_h(text);
            }
        }
    }
    (w.min(460.0).ceil(), h.ceil())
}

fn card_h(text: &[String]) -> f32 {
    CARD + text.len().saturating_sub(1) as f32 * CARD_LINE + 6.0
}

fn choice_w(s: &str, fonts: &mut Fonts) -> f32 {
    fonts.measure(s, 12.5, 500).0.ceil() + 18.0
}

pub fn layout(items: &[Item], w: f32, fonts: &mut Fonts) -> Vec<Zone> {
    let mut y = PAD;
    let mut out = vec![];
    let right = w - PAD - 4.0;
    for i in items {
        match i {
            Item::Head(_) => y += HEAD,
            Item::Line => y += LINE,
            Item::Row { act, keep, .. } => {
                out.push(Zone { r: rect(PAD, y, w - PAD * 2.0, ROW), act: act.clone(), keep: *keep });
                y += ROW;
            }
            Item::Lit { act, .. } => {
                out.push(Zone { r: rect(PAD, y, w - PAD * 2.0, ROW), act: act.clone(), keep: false });
                y += ROW;
            }
            Item::Dots { act, keep, .. } => {
                out.push(Zone { r: rect(PAD, y, w - PAD * 2.0, ROW), act: act.clone(), keep: *keep });
                y += ROW;
            }
            Item::Form { act, .. } => {
                out.push(Zone { r: rect(PAD, y, w - PAD * 2.0, ROW), act: act.clone(), keep: true });
                y += ROW;
            }
            Item::Step { less, more, .. } => {
                let b = |x: f32| rect(x, y + 2.0, BUTTON, ROW - 4.0);
                out.push(Zone { r: b(right - BUTTON * 2.0 - VALUE), act: less.clone(), keep: true });
                out.push(Zone { r: b(right - BUTTON), act: more.clone(), keep: true });
                y += ROW;
            }
            Item::Choice { of, .. } => {
                let widths: Vec<f32> = of.iter().map(|o| choice_w(&o.0, fonts)).collect();
                let mut x = right - widths.iter().sum::<f32>();
                for (o, cw) in of.iter().zip(widths) {
                    out.push(Zone { r: rect(x, y + 2.0, cw, ROW - 4.0), act: o.2.clone(), keep: true });
                    x += cw;
                }
                y += ROW;
            }
            Item::Note(..) => y += NOTE,
            Item::Card { text, button, act, .. } => {
                let h = card_h(text);
                // The button comes first: it lies on the card, and the first one hit counts.
                if let Some((name, act)) = button {
                    let bw = choice_w(name, fonts);
                    out.push(Zone { r: rect(right - bw, y + h / 2.0 - 13.0, bw, 26.0), act: act.clone(), keep: true });
                }
                out.push(Zone { r: rect(PAD, y, w - PAD * 2.0, h), act: act.clone(), keep: true });
                y += h;
            }
        }
    }
    out
}

/// The rows that are lit, on top of what `paint` made. `phase` is how far the light has run, in turns.
pub fn paint_lit(p: &mut Painter, m: &Menu, pal: &Palette, phase: f32) {
    let mut y = PAD;
    for i in &m.items {
        if let Item::Lit { label, .. } = i {
            let r = rect(PAD, y, m.size.0 - PAD * 2.0, ROW);
            let hover = m.hover.and_then(|n| m.zones.get(n)).is_some_and(|z| (z.r.y - y).abs() < 0.5);
            let edge = rect(r.x + 1.0, r.y + 1.0, r.w - 2.0, r.h - 2.0);
            p.rainbow(edge, 7.5, phase, if hover { 0.34 } else { 0.18 });
            p.edge_lights(edge, 7.5.into(), phase, Rgb::Rainbow, 1.5, pal.rim, pal.accent, &[]);
            p.text(label, rect(r.x + 32.0, r.y, r.w - 40.0, r.h), 13.0, 500, pal.text, 0.0);
        }
        y += height(i);
    }
}

/// How much room an item takes from top to bottom.
fn height(i: &Item) -> f32 {
    match i {
        Item::Head(_) => HEAD,
        Item::Line => LINE,
        Item::Note(..) => NOTE,
        Item::Card { text, .. } => card_h(text),
        _ => ROW,
    }
}

pub fn paint(p: &mut Painter, m: &Menu, pal: &Palette, trim: Option<Trim>) {
    let (w, h) = m.size;
    let tint = |c: bbb_core::color::Color| c.alpha((c.a + 0.12).min(0.97));
    p.panel(rect(0.0, 0.0, w, h), RADIUS.into(), (tint(pal.tint.0), tint(pal.tint.1)), pal.rim, None, 0.0, trim);
    let lit = pal.glow.alpha((pal.glow.a * 2.6).min(0.3));
    if let Some(z) = m.hover.and_then(|n| m.zones.get(n)) {
        p.fill(z.r, 8.0, lit);
    }
    // Zones come in the order of the items, so walking both together finds each its place.
    let mut zones = m.zones.iter().map(|z| z.r);
    let mut y = PAD;
    for i in &m.items {
        let r = rect(PAD, y, w - PAD * 2.0, ROW);
        let words = rect(r.x + 32.0, r.y, r.w - 40.0, r.h);
        match i {
            Item::Head(s) => {
                p.text(s, rect(PAD + 12.0, y + 3.0, w - PAD * 2.0 - 24.0, HEAD - 3.0), 12.0, 600, pal.dim, 0.0);
                y += HEAD;
                continue;
            }
            Item::Line => {
                p.fill(rect(PAD + 10.0, y + LINE / 2.0 - 0.5, w - PAD * 2.0 - 20.0, 1.0), 0.5, pal.line);
                y += LINE;
                continue;
            }
            Item::Row { label, check, .. } => {
                zones.next();
                if *check == Some(true) {
                    p.glyph(CHECK, rect(r.x + 6.0, r.y, 22.0, r.h), 15.0, pal.accent);
                }
                p.text(label, words, 13.0, 400, pal.text, 0.0);
            }
            // Left to `paint_lit`, which comes back for it again and again.
            Item::Lit { .. } => {
                zones.next();
            }
            Item::Dots { label, of, value, on, .. } => {
                zones.next();
                if *on {
                    p.glyph(CHECK, rect(r.x + 6.0, r.y, 22.0, r.h), 15.0, pal.accent);
                }
                p.text(label, words, 13.0, 400, pal.text, 0.0);
                let x = w - PAD - 10.0 - of.len() as f32 * DOT;
                for (n, c) in of.iter().enumerate() {
                    let (cx, cy) = (x + (n as f32 + 0.5) * DOT, r.cy());
                    // A ring around it, or a dot of the menu's own colour would not be there.
                    p.circle(cx, cy, 7.5, pal.faint);
                    p.circle(cx, cy, 6.5, *c);
                }
                p.text(value, rect(r.x + 32.0, r.y, x - 10.0 - r.x - 32.0, r.h), 12.5, 500, pal.dim, 1.0);
            }
            Item::Form { label, form, corner, on, .. } => {
                zones.next();
                if *on {
                    p.glyph(CHECK, rect(r.x + 6.0, r.y, 22.0, r.h), 15.0, pal.accent);
                }
                let pic = rect(r.x + 33.0, r.y + 5.0, 36.0, 18.0);
                p.fill_form(pic, Outline::new(*form, *corner, pic.h, 0.5), if *on { pal.accent } else { pal.dim });
                p.text(label, rect(r.x + 80.0, r.y, r.w - 86.0, r.h), 13.0, 400, pal.text, 0.0);
            }
            Item::Step { label, value, arrows, .. } => {
                p.text(label, words, 13.0, 400, pal.text, 0.0);
                let (Some(a), Some(b)) = (zones.next(), zones.next()) else { return };
                let (less, more) = if *arrows { ("‹", "›") } else { ("−", "+") };
                p.fill(a, 8.0, pal.track);
                p.fill(b, 8.0, pal.track);
                p.text(less, a, 15.0, 600, pal.text, 0.5);
                p.text(more, b, 15.0, 600, pal.text, 0.5);
                p.text(value, rect(a.right(), r.y, VALUE, r.h), 12.5, 500, pal.dim, 0.5);
            }
            Item::Choice { label, of } => {
                p.text(label, words, 13.0, 400, pal.text, 0.0);
                for (name, on, _) in of {
                    let Some(z) = zones.next() else { return };
                    if *on {
                        p.fill(z, 8.0, pal.accent);
                    }
                    p.text(name, z, 12.5, 500, if *on { pal.on_accent } else { pal.dim }, 0.5);
                }
            }
            Item::Note(s, warn) => {
                p.text(s, rect(PAD + 12.0, y, w - PAD * 2.0 - 16.0, NOTE), 12.5, 400, if *warn { pal.warn } else { pal.dim }, 0.0);
                y += NOTE;
                continue;
            }
            Item::Card { icon, title, text, button, .. } => {
                let h = card_h(text);
                let b = button.as_ref().and_then(|b| Some((b, zones.next()?)));
                zones.next();
                p.glyph(*icon, rect(r.x + 8.0, y, 28.0, h), 21.0, pal.accent);
                let words = rect(r.x + 46.0, y + 4.0, w - 60.0, 18.0);
                p.text(title, words, 13.0, 600, pal.text, 0.0);
                for (n, t) in text.iter().enumerate() {
                    p.text(t, rect(words.x, y + 22.0 + n as f32 * CARD_LINE, words.w, CARD_LINE), 12.0, 400, pal.dim, 0.0);
                }
                if let Some(((name, _), z)) = b {
                    p.fill(z, 9.0, pal.accent);
                    p.text(name, z, 12.5, 500, pal.on_accent, 0.5);
                }
                y += h;
                continue;
            }
        }
        y += ROW;
    }
}
