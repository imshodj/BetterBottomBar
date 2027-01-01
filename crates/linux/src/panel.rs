//! What a plugin opens out of the bar: a board of pictures that unfolds from its button, as a folder
//! does, and folds back into it.

use crate::bar::Act;
use crate::paint::{blit, Painter};
use crate::{App, Shape};
use bbb_core::color::Color;
use bbb_core::{rect, Rect};
use bbb_motion::Animated;
use bbb_plugins::{Panel, Tone};
use smithay_client_toolkit::compositor::FrameCallbackData;
use smithay_client_toolkit::shell::xdg::{popup::Popup, XdgPositioner};
use smithay_client_toolkit::shm::slot::SlotPool;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform};
use wayland_client::protocol::wl_shm;
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1;
use wayland_protocols::xdg::shell::client::xdg_positioner::{Anchor, ConstraintAdjustment, Gravity};

const PAD: f32 = 12.0;
const HEAD: f32 = 36.0;
const GAP: f32 = 10.0;
const RADIUS: f32 = 20.0;
const CARD_RADIUS: f32 = 11.0;
const BACK: char = '\u{F004D}';
/// How long after a click a plugin may still open one: never out of nowhere.
const ASKED: Duration = Duration::from_secs(10);

/// The click a panel may come from.
pub struct Asked {
    plugin: String,
    part: String,
    oi: usize,
    when: Instant,
}

struct Picture {
    img: Pixmap,
    /// At the size it is drawn at, corners and all.
    ready: Option<Pixmap>,
}

pub struct Open {
    pub popup: Popup,
    effect: Option<ExtBackgroundEffectSurfaceV1>,
    plugin: String,
    part: String,
    n: i64,
    what: Panel,
    oi: usize,
    /// Columns and rows it has room for.
    grid: (usize, usize),
    size: (f32, f32),
    zoom: f32,
    scale: i32,
    /// The button it comes out of, in its own units.
    from: Rect,
    /// From the button (0) to all of it (1).
    grown: Animated,
    folding: bool,
    pool: Option<SlotPool>,
    zones: Vec<(Rect, String)>,
    hover: Option<String>,
    pictures: HashMap<String, Picture>,
    /// What is on it, without the glass: while it unfolds only this is stretched.
    face: Option<Pixmap>,
    configured: bool,
    dirty: bool,
    waiting: bool,
}

/// Columns for so many cards, and how wide each is.
fn grid(n: usize) -> (usize, f32) {
    match n {
        0 | 1 => (1, 720.0),
        2 => (2, 460.0),
        3 | 4 => (2, 400.0),
        5..=9 => (3, 330.0),
        10..=16 => (4, 280.0),
        _ => (5, 240.0),
    }
}
fn size(n: usize) -> ((usize, usize), (f32, f32)) {
    let (cols, w) = grid(n);
    let rows = n.max(1).div_ceil(cols);
    ((cols, rows), (cols as f32 * (w + GAP) - GAP + 2.0 * PAD, rows as f32 * (w * 9.0 / 16.0 + GAP) - GAP + HEAD + 2.0 * PAD))
}

impl Open {
    /// Where the cards go; a single one in a board made for more has all the room.
    fn room(&self) -> Rect {
        rect(PAD, PAD + HEAD, self.size.0 - 2.0 * PAD, self.size.1 - HEAD - 2.0 * PAD)
    }
    fn card(&self, i: usize) -> Rect {
        let room = self.room();
        let n = self.what.cards.len();
        if n == 1 {
            return room;
        }
        let (cols, rows) = self.grid;
        let (w, h) = ((room.w + GAP) / cols as f32 - GAP, (room.h + GAP) / rows as f32 - GAP);
        // The last row is centred when it is not full.
        let row = i / cols;
        let here = (n - row * cols).min(cols);
        let x0 = room.x + (cols - here) as f32 * (w + GAP) / 2.0;
        rect(x0 + (i % cols) as f32 * (w + GAP), room.y + row as f32 * (h + GAP), w, h)
    }
    /// Where it is now, on its way from the button.
    fn frame(&self, t: f32) -> (Rect, f32) {
        let (f, (w, h)) = (self.from, self.size);
        let mix = |a: f32, b: f32| a + (b - a) * t;
        // A spring swings past its end, but there is no room beyond the surface.
        let r = rect(mix(f.x, 0.0).max(0.0), mix(f.y, 0.0).max(0.0), mix(f.w, w).min(w), mix(f.h, h).min(h));
        (r, mix(f.h / 2.0, RADIUS).clamp(4.0, r.h / 2.0))
    }
}

impl App {
    /// A click on a plugin's part; `true` if it only folded the panel that came out of it.
    pub fn panel_asked(&mut self, plugin: &str, part: &str) -> bool {
        if self.panel_shut.take().is_some_and(|(p, q)| p == plugin && q == part) {
            return true;
        }
        let oi = self.at.map_or(0, |a| a.0);
        self.panel_asked = Some(Asked { plugin: plugin.into(), part: part.into(), oi, when: Instant::now() });
        false
    }

    /// The bar was pressed: what is open folds.
    pub fn panel_press(&mut self) {
        self.panel_shut = self.panel.as_ref().filter(|p| !p.folding).map(|p| (p.plugin.clone(), p.part.clone()));
        self.panel_fold();
    }

    pub fn panel_news(&mut self, plugin: String, n: i64, first: bool, what: Option<Panel>) {
        let Some(what) = what else {
            if self.panel.as_ref().is_some_and(|p| p.plugin == plugin && p.n == n) {
                self.panel_fold();
            }
            return;
        };
        if !first {
            let Some(p) = self.panel.as_mut().filter(|p| p.plugin == plugin && p.n == n && !p.folding) else { return };
            if p.what == what {
                return;
            }
            let more = what.cards.len() > p.grid.0 * p.grid.1;
            p.what = what;
            p.face = None;
            p.dirty = true;
            if more {
                // It needs another size: the same one again, already unfolded.
                let (oi, part) = (p.oi, p.part.clone());
                if let Some(old) = self.panel_take() {
                    self.panel_open(oi, plugin, part, n, old.what, old.pictures, true);
                }
            }
            return;
        }
        match self.panel_asked.take() {
            Some(a) if a.plugin == plugin && a.when.elapsed() < ASKED => self.panel_open(a.oi, plugin, a.part, n, what, HashMap::new(), false),
            _ => self.plugs.panel(&plugin, n, "closed"),
        }
    }

    pub fn panel_picture(&mut self, plugin: &str, name: String, img: Pixmap) {
        let Some(p) = self.panel.as_mut().filter(|p| p.plugin == plugin) else { return };
        if !p.pictures.contains_key(&name) && p.pictures.len() >= 40 {
            return;
        }
        if p.what.cards.iter().any(|c| c.picture == name) {
            p.face = None;
            p.dirty = true;
        }
        p.pictures.insert(name, Picture { img, ready: None });
    }

    #[allow(clippy::too_many_arguments)]
    fn panel_open(&mut self, oi: usize, plugin: String, part: String, n: i64, what: Panel, pictures: HashMap<String, Picture>, whole: bool) {
        self.close_menu();
        self.preview_close();
        self.panel_close();
        if self.panel_popup(oi, &plugin, &part, n, what, pictures, whole).is_none() {
            self.plugs.panel(&plugin, n, "closed");
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn panel_popup(&mut self, oi: usize, plugin: &str, part: &str, n: i64, what: Panel, pictures: HashMap<String, Picture>, whole: bool) -> Option<()> {
        let (xdg, seat, qh) = (self.xdg.as_ref()?, self.seat.as_ref()?, self.qh.clone()?);
        let o = self.outs.get(oi)?;
        let mine = |s: &&crate::bar::Spot, exact: bool| matches!(&s.act, Act::Plugin { id, part: p } if id == plugin && (!exact || p == part));
        let at = o.spots.iter().find(|s| mine(s, true)).or_else(|| o.spots.iter().find(|s| mine(s, false)))?.r;
        // The whole bubble, if the plugin has one to itself and it is not a long one.
        let bubble = o.shape.islands.iter().map(|i| i.1).find(|r| r.contains(at.cx(), at.cy())).unwrap_or(at);
        let at = if bubble.w < at.w * 1.8 { bubble } else { at };
        let z = self.zoom();
        let (sw, sh) = self.outputs.info(&o.output).and_then(|i| i.logical_size).map_or((1920.0, 1080.0), |s| (s.0 as f32, s.1 as f32));
        let (grid, size) = size(what.cards.len());
        let zoom = z.min((sh - self.strip() * z - 24.0) / size.1).min((sw - 24.0) / size.0).max(0.2);
        let (w, h) = ((size.0 * zoom).ceil(), (size.1 * zoom).ceil());
        let pos = XdgPositioner::new(xdg).ok()?;
        pos.set_size(w as i32, h as i32);
        pos.set_anchor_rect((at.cx() * z) as i32 - 1, (bubble.y * z) as i32 - 1, 2, 2);
        pos.set_anchor(Anchor::Top);
        pos.set_gravity(Gravity::Top);
        pos.set_offset(0, -6);
        pos.set_constraint_adjustment(ConstraintAdjustment::SlideX | ConstraintAdjustment::SlideY | ConstraintAdjustment::FlipY);
        let surface = self.compositor.create_surface(&qh);
        let popup = Popup::from_surface(None, &pos, &qh, surface, xdg).ok()?;
        o.layer.get_popup(popup.xdg_popup());
        popup.xdg_popup().grab(seat, self.press_serial);
        popup.wl_surface().set_buffer_scale(o.scale);
        let effect = self.effects.as_ref().map(|m| m.get_background_effect(popup.wl_surface(), &qh, crate::Fx));
        popup.wl_surface().commit();
        // Until it is told where it is: out of the middle of its lower edge.
        let b = (at.w * z / zoom, at.h * z / zoom);
        let from = rect((size.0 - b.0) / 2.0, size.1 - b.1, b.0, b.1);
        let mut grown = Animated::new(if whole { 1.0 } else { 0.0 });
        grown.go(Instant::now(), 1.0, self.motion.panel());
        self.panel = Some(Open {
            popup,
            effect,
            plugin: plugin.into(),
            part: part.into(),
            n,
            what,
            oi,
            grid,
            size,
            zoom,
            scale: o.scale,
            from,
            grown,
            folding: false,
            pool: None,
            zones: vec![],
            hover: None,
            pictures,
            face: None,
            configured: false,
            dirty: true,
            waiting: false,
        });
        self.hover_to(None);
        Some(())
    }

    /// Where KWin put it: that is where the button lies, seen from it. `x` is in the bar's pixels.
    pub fn panel_placed(&mut self, popup: &Popup, x: i32) {
        let z = self.zoom();
        let spring = self.motion.panel();
        let Some(p) = self.panel.as_mut().filter(|p| &p.popup == popup) else { return };
        let middle = self.outs.get(p.oi).and_then(|o| o.spots.iter().find(|s| matches!(&s.act, Act::Plugin { id, part } if *id == p.plugin && *part == p.part))).map(|s| s.r.cx() * z);
        if let Some(m) = middle {
            p.from.x = ((m - x as f32) / p.zoom - p.from.w / 2.0).clamp(0.0, (p.size.0 - p.from.w).max(0.0));
        }
        if !p.configured {
            // Its time starts now, not while KWin was still finding it a place.
            let now = Instant::now();
            let from = p.grown.value(now).min(0.05);
            if p.grown.value(now) < 1.0 {
                p.grown = Animated::new(from);
                p.grown.go(now, 1.0, spring);
            }
        }
        p.configured = true;
        p.dirty = true;
    }

    /// Back into the button. The plugin hears of it at once.
    pub fn panel_fold(&mut self) {
        let spring = self.motion.retreat();
        let Some(p) = self.panel.as_mut().filter(|p| !p.folding) else { return };
        p.folding = true;
        p.hover = None;
        p.dirty = true;
        p.grown.go(Instant::now(), 0.0, spring);
        let (plugin, n) = (p.plugin.clone(), p.n);
        self.plugs.panel(&plugin, n, "closed");
    }
    /// Gone at once: KWin took it away, or something else needs its place.
    pub fn panel_close(&mut self) {
        let Some(p) = self.panel_take() else { return };
        if !p.folding {
            self.plugs.panel(&p.plugin, p.n, "closed");
        }
    }
    fn panel_take(&mut self) -> Option<Open> {
        let p = self.panel.take()?;
        if let Some(e) = &p.effect {
            e.destroy();
        }
        p.popup.xdg_popup().destroy();
        Some(p)
    }
    pub fn panel_moving(&self, now: Instant) -> bool {
        self.panel.as_ref().is_some_and(|p| p.configured && (p.folding || !p.grown.settled(now)))
    }
    pub fn panel_frame(&mut self, surface: &wayland_client::protocol::wl_surface::WlSurface) {
        if let Some(p) = self.panel.as_mut().filter(|p| p.popup.wl_surface() == surface) {
            p.waiting = false;
        }
    }
    pub fn panel_is(&self, surface: &wayland_client::protocol::wl_surface::WlSurface) -> bool {
        self.panel.as_ref().is_some_and(|p| p.popup.wl_surface() == surface)
    }

    pub fn panel_pointer(&mut self, at: Option<(f32, f32)>, click: Option<u32>) {
        let Some(p) = self.panel.as_mut().filter(|p| !p.folding) else { return };
        let hit = at.map(|(x, y)| (x / p.zoom, y / p.zoom)).and_then(|(x, y)| p.zones.iter().find(|z| z.0.contains(x, y))).map(|z| z.1.clone());
        if hit != p.hover {
            p.hover = hit.clone();
            p.face = None;
            p.dirty = true;
        }
        if let (Some(crate::BTN_LEFT), Some(what)) = (click, hit) {
            let (plugin, n) = (p.plugin.clone(), p.n);
            // A click here may be what a dialog or another panel comes from.
            self.plugs.panel(&plugin, n, &what);
        }
    }

    pub fn draw_panel(&mut self) {
        let now = Instant::now();
        // A plugin that was turned off takes its panel with it.
        if self.panel.as_ref().is_some_and(|p| !self.plugs.running(&p.plugin)) {
            return self.panel_close();
        }
        let Some(p) = &mut self.panel else { return };
        let moving = !p.grown.settled(now);
        if p.folding && !moving {
            return self.panel_close();
        }
        if !p.configured || p.waiting || !(p.dirty || moving) {
            return;
        }
        let started = Instant::now();
        let k = p.scale as f32 * p.zoom;
        let (pw, ph) = ((p.size.0 * p.zoom).ceil() as u32 * p.scale as u32, (p.size.1 * p.zoom).ceil() as u32 * p.scale as u32);
        let Some(mut pm) = Pixmap::new(pw.max(1), ph.max(1)) else { return };
        let pal = crate::theme::readable(self.pal);
        if p.face.is_none() {
            let Some(mut f) = Pixmap::new(pw.max(1), ph.max(1)) else { return };
            let mut d = Painter { pm: &mut f, k, fonts: &mut self.fonts, cache: &mut self.cache };
            face(p, &mut d, &pal);
            p.face = Some(f);
        }
        let t = p.grown.value(now).max(0.0);
        let (r, radius) = p.frame(t);
        let whole = !moving && !p.folding;
        {
            let tint = |c: Color| c.alpha((c.a + 0.12).min(0.97));
            let trim = crate::theme::trim(&self.cfg, 1.0);
            let mut d = Painter { pm: &mut pm, k, fonts: &mut self.fonts, cache: &mut self.cache };
            if whole {
                d.panel(r, radius.into(), (tint(pal.tint.0), tint(pal.tint.1)), pal.rim, None, 0.0, trim);
            } else {
                // Every frame has another size, which is not worth keeping.
                d.glass(r, radius.into(), (tint(pal.tint.0), tint(pal.tint.1)), pal.rim, None, 0.0, trim);
            }
        }
        if let Some(f) = &p.face {
            if whole {
                blit(&mut pm, f, 0, 0);
            } else {
                let (sx, sy) = (r.w / p.size.0, r.h / p.size.1);
                let paint = PixmapPaint { opacity: ((t - 0.08) / 0.5).clamp(0.0, 1.0), quality: FilterQuality::Bilinear, ..Default::default() };
                pm.draw_pixmap(0, 0, f.as_ref(), &paint, Transform::from_row(sx, 0.0, 0.0, sy, r.x * k, r.y * k), None);
            }
        }
        let pool = p.pool.get_or_insert_with(|| SlotPool::new((pw * ph * 4) as usize, &self.shm).expect("shared memory"));
        let Ok((buffer, canvas)) = pool.create_buffer(pw as i32, ph as i32, pw as i32 * 4, wl_shm::Format::Argb8888) else { return };
        crate::to_wayland(canvas, &pm);
        let surf = p.popup.wl_surface();
        crate::set_blur(&self.compositor, p.effect.as_ref(), &Shape { blur: vec![(r, radius.into())], ..Default::default() }, p.zoom);
        surf.set_buffer_scale(p.scale);
        surf.damage_buffer(0, 0, pw as i32, ph as i32);
        if let Some(qh) = &self.qh {
            surf.frame(qh, FrameCallbackData(surf.clone()));
            p.waiting = true;
        }
        let _ = buffer.attach_to(surf);
        surf.commit();
        p.dirty = false;
        if std::env::var_os("BBB_DEBUG").is_some() {
            eprintln!("betterbottombar: panel drawn in {:?}", started.elapsed());
        }
    }
}

/// Everything on it, and where it can be clicked.
fn face(p: &mut Open, d: &mut Painter, pal: &bbb_core::color::Palette) {
    let k = d.k;
    let (w, _) = p.size;
    let lit = pal.glow.alpha((pal.glow.a * 2.6).min(0.3));
    let over = |what: &str| p.hover.as_deref() == Some(what);
    let mut zones = vec![];
    let mut x = PAD + 6.0;
    let head = rect(0.0, PAD - 4.0, w, HEAD);
    if p.what.back {
        let r = rect(PAD, head.y + 3.0, 30.0, 30.0);
        d.fill(r, 15.0, if over("back") { lit } else { pal.track });
        d.glyph(BACK, r, 17.0, pal.text);
        zones.push((r, "back".to_string()));
        x = r.right() + 10.0;
    }
    let mut right = w - PAD;
    for (i, b) in p.what.buttons.iter().enumerate().rev() {
        let what = format!("button:{i}");
        let words = if b.label.is_empty() { 0.0 } else { (d.fonts.measure(&b.label, 12.5, 500).0 * 1.05).ceil() };
        let icon = bbb_plugins::icon(&b.icon);
        let bw = words + if icon.is_some() { 22.0 } else { 0.0 } + 20.0;
        let r = rect(right - bw, head.y + 4.0, bw, 28.0);
        d.fill(r, 14.0, if over(&what) { lit } else { pal.track });
        let mut tx = r.x + 10.0;
        if let Some(g) = icon {
            d.glyph(g, rect(tx - 2.0, r.y, 18.0, r.h), 15.0, pal.accent);
            tx += 22.0;
        }
        d.text(&b.label, rect(tx, r.y, words + 2.0, r.h), 12.5, 500, pal.text, 0.0);
        zones.push((r, what));
        right = r.x - 8.0;
    }
    let title = crate::popup::fitted(d.fonts, &p.what.title, 15.0, 600, (right - x - 10.0).max(20.0));
    d.text(&title, rect(x, head.y, right - x, head.h), 15.0, 600, pal.text, 0.0);
    let after = x + d.fonts.measure(&title, 15.0, 600).0 + 12.0;
    if !p.what.note.is_empty() && right - after > 40.0 {
        let note = crate::popup::fitted(d.fonts, &p.what.note, 12.5, 400, right - after - 8.0);
        d.text(&note, rect(after, head.y + 1.0, right - after, head.h), 12.5, 400, pal.dim, 0.0);
    }
    for i in 0..p.what.cards.len() {
        let (c, room) = (p.what.cards[i].clone(), p.card(i));
        let what = format!("card:{}", c.id);
        let lone = p.what.cards.len() == 1;
        let mut r = room;
        match p.pictures.get_mut(&c.picture).filter(|_| !c.picture.is_empty()) {
            Some(pic) => {
                if lone {
                    // All of it, however it is shaped.
                    let (iw, ih) = (pic.img.width() as f32, pic.img.height() as f32);
                    let s = (room.w / iw).min(room.h / ih);
                    r = room.center(iw * s, ih * s);
                }
                let (tw, th) = ((r.w * k).round().max(1.0) as u32, (r.h * k).round().max(1.0) as u32);
                if pic.ready.as_ref().is_none_or(|q| (q.width(), q.height()) != (tw, th)) {
                    pic.ready = card_picture(d, &pic.img, tw, th, !c.label.is_empty());
                }
                if let Some(q) = &pic.ready {
                    blit(d.pm, q, (r.x * k).round() as i32, (r.y * k).round() as i32);
                }
                let words = rect(r.x + 12.0, r.bottom() - 30.0, r.w - 24.0, 24.0);
                card_words(d, &c, words, Color::WHITE, Color::WHITE.alpha(0.75));
            }
            None => {
                d.fill(r, CARD_RADIUS, pal.track);
                if let Some(g) = bbb_plugins::icon(&c.icon) {
                    d.glyph(g, rect(r.x, r.y - 8.0, r.w, r.h), 34.0, if c.tone == Tone::Dim { pal.faint } else { pal.dim });
                }
                card_words(d, &c, rect(r.x + 12.0, r.bottom() - 30.0, r.w - 24.0, 24.0), if c.tone == Tone::Dim { pal.dim } else { pal.text }, pal.dim);
            }
        }
        if c.clicks {
            if over(&what) {
                d.fill(r, CARD_RADIUS, Color::WHITE.alpha(0.1));
            }
            zones.push((r, what));
        }
    }
    p.zones = zones;
}

fn card_words(d: &mut Painter, c: &bbb_plugins::Card, r: Rect, strong: Color, soft: Color) {
    let note = if c.note.is_empty() { 0.0 } else { d.fonts.measure(&c.note, 12.0, 400).0.ceil() + 8.0 };
    let label = crate::popup::fitted(d.fonts, &c.label, 13.0, 600, (r.w - note).max(20.0));
    d.text(&label, r, 13.0, 600, strong, 0.0);
    d.text(&c.note, r, 12.0, 400, soft, 1.0);
}

/// Cut to its card, darker at the foot where the name stands.
fn card_picture(d: &mut Painter, img: &Pixmap, w: u32, h: u32, name: bool) -> Option<Pixmap> {
    let mut tmp = Pixmap::new(w, h)?;
    let k = d.k;
    {
        let mut inner = Painter { pm: &mut tmp, k, fonts: &mut *d.fonts, cache: &mut *d.cache };
        inner.cover(img, rect(0.0, 0.0, w as f32 / k, h as f32 / k), CARD_RADIUS);
    }
    if name {
        let deep = (56.0 * k).min(h as f32);
        let top = h as f32 - deep;
        let row = w as usize * 4;
        for (y, line) in tmp.data_mut().chunks_exact_mut(row).enumerate().skip(top as usize) {
            let dark = 1.0 - 0.62 * ((y as f32 - top) / deep).clamp(0.0, 1.0);
            let dark = (dark * 256.0) as u32;
            for px in line.chunks_exact_mut(4) {
                for c in &mut px[..3] {
                    *c = ((*c as u32 * dark) >> 8) as u8;
                }
            }
        }
    }
    Some(tmp)
}

/// A picture as it came over the network, no larger than a panel can show.
pub fn decode(bytes: &[u8]) -> Result<Pixmap, String> {
    let mut r = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height, limits.max_alloc) = (Some(8192), Some(8192), Some(160 << 20));
    r.limits(limits);
    let img = r.decode().map_err(|e| format!("not a picture: {e}"))?;
    let (w, h) = (img.width() as f32, img.height() as f32);
    let k = (1600.0 / w).min(1000.0 / h);
    let img = if k < 1.0 { img.thumbnail_exact((w * k).max(1.0) as u32, (h * k).max(1.0) as u32) } else { img }.into_rgba8();
    let mut pm = Pixmap::new(img.width(), img.height()).ok_or("an empty picture")?;
    for (d, s) in pm.data_mut().chunks_exact_mut(4).zip(img.chunks_exact(4)) {
        let a = s[3] as u32;
        d.copy_from_slice(&[(s[0] as u32 * a / 255) as u8, (s[1] as u32 * a / 255) as u8, (s[2] as u32 * a / 255) as u8, s[3]]);
    }
    Ok(pm)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_number_of_cards_has_room() {
        for n in 0..=30 {
            let ((c, r), (w, h)) = size(n);
            assert!(c * r >= n.max(1) && c * (r - 1) < n.max(1), "{n}");
            assert!(w > 400.0 && h > 200.0);
        }
    }
    #[test]
    fn only_pictures_are_taken_and_large_ones_shrunk() {
        assert!(decode(b"<html>").is_err() && decode(b"").is_err());
        let mut b = std::io::Cursor::new(vec![]);
        image::DynamicImage::new_rgb8(3200, 1800).write_to(&mut b, image::ImageFormat::Jpeg).unwrap();
        let p = decode(b.get_ref()).unwrap();
        assert_eq!((p.width(), p.height()), (1600, 900));
    }
}
