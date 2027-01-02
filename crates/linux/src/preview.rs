//! Shift over an app's icon: its open windows, as pictures, above it. A click goes to one.

use crate::bar::Act;
use crate::sources::Msg;
use crate::{App, Shape};
use bbb_core::{rect, Rect};
use smithay_client_toolkit::dispatch2::Dispatch2;
use smithay_client_toolkit::shell::xdg::{popup::Popup, XdgPositioner};
use smithay_client_toolkit::shm::slot::SlotPool;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;
use wayland_client::protocol::{wl_keyboard, wl_shm};
use wayland_client::{Connection, QueueHandle};
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1;
use wayland_protocols::xdg::shell::client::xdg_positioner::{Anchor, ConstraintAdjustment, Gravity};

const PAD: f32 = 8.0;
const CARD: (f32, f32) = (200.0, 146.0);
const PICTURE: (f32, f32) = (184.0, 104.0);
const RADIUS: f32 = 18.0;
const CROSS: char = '\u{F0156}';
/// How long the pointer may be on its way from the icon to the pictures.
const GRACE: Duration = Duration::from_millis(350);

pub struct Preview {
    pub popup: Popup,
    effect: Option<ExtBackgroundEffectSurfaceV1>,
    app: String,
    oi: usize,
    windows: Vec<String>,
    cols: usize,
    size: (f32, f32),
    zoom: f32,
    scale: i32,
    pool: Option<SlotPool>,
    /// The window under the pointer, and whether it is on its cross.
    hover: Option<(usize, bool)>,
    pub configured: bool,
    pub dirty: bool,
    pub inside: bool,
    left: Option<Instant>,
}

impl Preview {
    fn card(&self, n: usize) -> Rect {
        rect(PAD + (n % self.cols) as f32 * CARD.0, PAD + (n / self.cols) as f32 * CARD.1, CARD.0, CARD.1)
    }
    fn cross(&self, n: usize) -> Rect {
        let c = self.card(n);
        rect(c.right() - 32.0, c.y + 6.0, 24.0, 24.0)
    }
}

/// The keyboard is only listened to for Shift and Alt. KWin tells the window under the pointer which such
/// keys are held, without the bar ever taking the keyboard from the app in use.
pub struct Keys;
impl Dispatch2<wl_keyboard::WlKeyboard, App> for Keys {
    fn event(&self, app: &mut App, _: &wl_keyboard::WlKeyboard, e: wl_keyboard::Event, _: &Connection, _: &QueueHandle<App>) {
        // A panel holds the keyboard while it is open: Escape folds it.
        if matches!(e, wl_keyboard::Event::Key { key: 1, state: wayland_client::WEnum::Value(wl_keyboard::KeyState::Pressed), .. }) {
            app.panel_fold();
        }
        if let wl_keyboard::Event::Modifiers { mods_depressed, .. } = e {
            let shift = mods_depressed & 1 != 0;
            if shift != app.shift {
                app.shift = shift;
                app.preview_follow();
            }
            let alt = mods_depressed & 8 != 0;
            if alt != app.alt {
                app.alt = alt;
                app.alt_follow();
            }
        }
    }
}

impl App {
    /// The app under the pointer and where its icon is, if it has windows.
    fn preview_wanted(&self) -> Option<(usize, String, Rect)> {
        if !self.shift || self.menu.is_some() || self.panel.is_some() || self.scaling.is_some_and(|s| s.moved) {
            return None;
        }
        self.preview_over()
    }
    fn preview_over(&self) -> Option<(usize, String, Rect)> {
        let (oi, key) = self.hover.as_ref()?;
        let s = self.outs.get(*oi)?.spots.iter().find(|s| &s.key == key)?;
        let Act::App(id) = &s.act else { return None };
        Some((*oi, id.clone(), s.r))
    }
    fn preview_windows(&self, id: &str) -> Vec<String> {
        self.view_tasks().into_iter().find(|t| t.id == id).map(|t| t.windows).unwrap_or_default()
    }

    /// Opens, moves on to another app, or closes, as the pointer and the key have it now.
    pub fn preview_follow(&mut self) {
        let wanted = self.preview_wanted();
        if let Some((oi, id, at)) = wanted {
            if self.preview.as_ref().is_none_or(|p| p.app != id || p.oi != oi) {
                self.preview_open(oi, &id, at);
            }
        }
        let over = self.preview_over().map(|o| (o.0, o.1));
        let Some(p) = &mut self.preview else { return };
        let stays = p.inside || over.is_some_and(|(oi, id)| oi == p.oi && id == p.app);
        p.left = if stays { None } else { p.left.or_else(|| Some(Instant::now())) };
    }

    /// When the loop has to look again, though nothing happens.
    pub fn preview_due(&self) -> Option<Duration> {
        self.preview.as_ref()?.left.map(|t| GRACE.saturating_sub(t.elapsed()))
    }

    pub fn preview_close(&mut self) {
        if let Some(p) = self.preview.take() {
            if let Some(e) = &p.effect {
                e.destroy();
            }
            p.popup.xdg_popup().destroy();
        }
        self.pictures.clear();
    }

    fn preview_open(&mut self, oi: usize, id: &str, at: Rect) {
        self.preview_close();
        let windows = self.preview_windows(id);
        let (Some(xdg), Some(qh), Some(o)) = (self.xdg.as_ref(), self.qh.clone(), self.outs.get(oi)) else { return };
        if windows.is_empty() {
            return;
        }
        let z = self.zoom();
        let (sw, sh) = self.outputs.info(&o.output).and_then(|i| i.logical_size).map_or((1920.0, 1080.0), |s| (s.0 as f32, s.1 as f32));
        let cols = (((sw - 32.0) / z - 2.0 * PAD) / CARD.0).floor().clamp(1.0, 5.0) as usize;
        let cols = cols.min(windows.len());
        let rows = windows.len().div_ceil(cols);
        let size = (cols as f32 * CARD.0 + 2.0 * PAD, rows as f32 * CARD.1 + 2.0 * PAD);
        let zoom = z.min((sh - self.strip() * z - 16.0) / size.1).max(0.3);
        let Ok(pos) = XdgPositioner::new(xdg) else { return };
        pos.set_size((size.0 * zoom).ceil() as i32, (size.1 * zoom).ceil() as i32);
        // From the top of the bubble, so the icon that grows stays clear of it.
        let top = o.shape.islands.iter().find(|i| i.1.contains(at.cx(), at.cy())).map_or(at.y, |i| i.1.y.min(at.y));
        pos.set_anchor_rect((at.cx() * z) as i32 - 1, ((top - 4.0) * z).max(0.0) as i32, 2, 2);
        pos.set_anchor(Anchor::Top);
        pos.set_gravity(Gravity::Top);
        pos.set_offset(0, -2);
        pos.set_constraint_adjustment(ConstraintAdjustment::SlideX | ConstraintAdjustment::SlideY | ConstraintAdjustment::FlipY);
        let surface = self.compositor.create_surface(&qh);
        let Ok(popup) = Popup::from_surface(None, &pos, &qh, surface, xdg) else { return };
        o.layer.get_popup(popup.xdg_popup());
        popup.wl_surface().set_buffer_scale(o.scale);
        let effect = self.effects.as_ref().map(|m| m.get_background_effect(popup.wl_surface(), &qh, crate::Fx));
        popup.wl_surface().commit();
        let k = zoom * o.scale as f32;
        let scale = o.scale;
        let (tx, list) = (self.tx.clone(), windows.clone());
        let fit = ((PICTURE.0 * k) as u32, (PICTURE.1 * k) as u32);
        std::thread::spawn(move || {
            for w in list {
                let picture = capture(&w, fit).map_err(|e| eprintln!("betterbottombar: no picture of a window: {e}")).ok();
                if tx.send(Msg::Picture(w, picture)).is_err() {
                    return;
                }
            }
        });
        self.preview = Some(Preview { popup, effect, app: id.into(), oi, windows, cols, size, zoom, scale, pool: None, hover: None, configured: false, dirty: true, inside: false, left: None });
    }

    pub fn preview_pointer(&mut self, at: Option<(f32, f32)>, click: Option<u32>) {
        let Some(p) = &mut self.preview else { return };
        p.inside = at.is_some();
        let hit = at.map(|(x, y)| (x / p.zoom, y / p.zoom)).and_then(|(x, y)| {
            let n = (0..p.windows.len()).find(|n| p.card(*n).contains(x, y))?;
            Some((n, p.cross(n).contains(x, y)))
        });
        if hit != p.hover {
            p.hover = hit;
            p.dirty = true;
        }
        if let (Some(button), Some((n, cross))) = (click, hit) {
            let w = p.windows[n].clone();
            if cross || button == crate::BTN_MIDDLE {
                self.windows.close(&w);
            } else if button == crate::BTN_LEFT {
                self.preview_close();
                self.windows.activate(&w);
            }
        }
        self.preview_follow();
    }

    /// Keeps up with windows that come and go, and draws.
    pub fn draw_preview(&mut self) {
        let Some(p) = &self.preview else { return };
        if p.left.is_some_and(|t| t.elapsed() >= GRACE) {
            return self.preview_close();
        }
        let now = self.preview_windows(&p.app);
        if now != p.windows {
            let (oi, id) = (p.oi, p.app.clone());
            let at = self.outs.get(oi).and_then(|o| o.spots.iter().find(|s| s.act == Act::App(id.clone()))).map(|s| s.r);
            match at {
                Some(at) if !now.is_empty() => self.preview_open(oi, &id, at),
                _ => self.preview_close(),
            }
            // The pointer may be on neither until it moves: give it the time to.
            if let Some(p) = &mut self.preview {
                p.left = None;
                p.inside = true;
            }
            return;
        }
        let icon = self.view_tasks().into_iter().find(|t| t.id == p.app).map(|t| t.icon).unwrap_or_default();
        let Some(p) = &mut self.preview else { return };
        if !p.configured || !p.dirty {
            return;
        }
        let k = p.scale as f32 * p.zoom;
        let (pw, ph) = ((p.size.0 * p.zoom).ceil() as u32 * p.scale as u32, (p.size.1 * p.zoom).ceil() as u32 * p.scale as u32);
        let Some(mut pm) = Pixmap::new(pw.max(1), ph.max(1)) else { return };
        let pal = self.pal;
        let big = self.icons.get(&icon, (44.0 * k).round() as u32);
        {
            let mut d = crate::paint::Painter { pm: &mut pm, k, fonts: &mut self.fonts, cache: &mut self.cache };
            let tint = |c: bbb_core::color::Color| c.alpha((c.a + 0.1).min(0.97));
            d.panel(rect(0.0, 0.0, p.size.0, p.size.1), RADIUS.into(), (tint(pal.tint.0), tint(pal.tint.1)), pal.rim, None, 0.0, crate::theme::trim(&self.cfg, 1.0));
            for (n, uuid) in p.windows.iter().enumerate() {
                let c = p.card(n);
                let over = p.hover.filter(|h| h.0 == n);
                if over.is_some() {
                    d.fill(c.inset(2.0, 2.0), 12.0, pal.glow.alpha((pal.glow.a * 2.6).min(0.3)));
                }
                let room = rect(c.x + (CARD.0 - PICTURE.0) / 2.0, c.y + 8.0, PICTURE.0, PICTURE.1);
                match self.pictures.get(uuid) {
                    Some(Some(img)) => {
                        let r = room.center(img.width() as f32 / k, img.height() as f32 / k);
                        d.cover(img, r, 7.0);
                    }
                    _ => {
                        d.fill(room, 8.0, pal.track);
                        if let Some(i) = &big {
                            d.image(i, room.center(44.0, 44.0), 1.0, 1.0);
                        }
                    }
                }
                let w = self.windows.all.get(uuid);
                let title = w.map(|w| w.title.as_str()).filter(|t| !t.is_empty()).unwrap_or("Window");
                let words = rect(c.x + 12.0, room.bottom() + 5.0, CARD.0 - 24.0, 22.0);
                let title = crate::popup::fitted(d.fonts, title, 12.5, 500, words.w);
                let active = w.is_some_and(|w| w.state & crate::tasks::ACTIVE != 0);
                d.text(&title, words, 12.5, 500, if active { pal.accent } else { pal.text }, 0.5);
                if let Some((_, cross)) = over {
                    let r = p.cross(n);
                    d.circle(r.cx(), r.cy(), 12.0, if cross { pal.bad } else { bbb_core::color::Color::BLACK.alpha(0.55) });
                    d.glyph(CROSS, r, 14.0, bbb_core::color::Color::WHITE);
                }
            }
        }
        let pool = p.pool.get_or_insert_with(|| SlotPool::new((pw * ph * 4) as usize, &self.shm).expect("shared memory"));
        let Ok((buffer, canvas)) = pool.create_buffer(pw as i32, ph as i32, pw as i32 * 4, wl_shm::Format::Argb8888) else { return };
        crate::to_wayland(canvas, &pm);
        let surf = p.popup.wl_surface();
        crate::set_blur(&self.compositor, p.effect.as_ref(), &Shape { blur: vec![(rect(0.0, 0.0, p.size.0, p.size.1), RADIUS.into())], ..Default::default() }, p.zoom);
        surf.set_buffer_scale(p.scale);
        surf.damage_buffer(0, 0, pw as i32, ph as i32);
        let _ = buffer.attach_to(surf);
        surf.commit();
        p.dirty = false;
    }
}

/// One picture of a window, no larger than `fit`, from KWin. It hands them only to programs whose
/// `.desktop` file asks for `org.kde.KWin.ScreenShot2`, which `--install` writes.
pub fn capture(uuid: &str, fit: (u32, u32)) -> Result<Pixmap, String> {
    use std::io::Read;
    use zbus::zvariant::{Fd, OwnedValue, Value};
    let e = |e: &dyn std::fmt::Display| e.to_string();
    let c = zbus::blocking::Connection::session().map_err(|x| e(&x))?;
    let (mut r, w) = std::io::pipe().map_err(|x| e(&x))?;
    let options: HashMap<&str, Value> = HashMap::from([("include-decoration", Value::from(true)), ("include-shadow", Value::from(false))]);
    let fd = Fd::from(std::os::fd::OwnedFd::from(w));
    let reply = c.call_method(Some("org.kde.KWin"), "/org/kde/KWin/ScreenShot2", Some("org.kde.KWin.ScreenShot2"), "CaptureWindow", &(uuid, options, &fd)).map_err(|x| e(&x))?;
    // Ours has to be closed, or the end of the picture is never reached.
    drop(fd);
    let m: HashMap<String, OwnedValue> = reply.body().deserialize().map_err(|x| e(&x))?;
    let n = |k: &str| m.get(k).and_then(|v| u32::try_from(v.clone()).ok()).unwrap_or(0);
    let (w, h, stride, format) = (n("width"), n("height"), n("stride"), n("format"));
    if w == 0 || h == 0 || stride < w * 4 || stride as u64 * h as u64 > 300 << 20 {
        return Err(format!("{w}x{h}, {stride} bytes a line"));
    }
    let mut raw = vec![0; stride as usize * h as usize];
    r.read_exact(&mut raw).map_err(|x| e(&x))?;
    // Qt's formats: 4 to 6 lie in memory as BGRA, 16 to 18 as RGBA; the first of each has no alpha.
    let (bgr, opaque) = match format {
        4..=6 => (true, format == 4),
        16..=18 => (false, format == 16),
        f => return Err(format!("a picture format not known here: {f}")),
    };
    let mut img = image::RgbaImage::new(w, h);
    for (y, row) in raw.chunks_exact(stride as usize).enumerate() {
        let start = y * w as usize * 4;
        for (d, s) in img.as_flat_samples_mut().samples[start..start + w as usize * 4].chunks_exact_mut(4).zip(row.chunks_exact(4)) {
            d.copy_from_slice(&if bgr { [s[2], s[1], s[0], s[3]] } else { [s[0], s[1], s[2], s[3]] });
            if opaque {
                d[3] = 255;
            }
        }
    }
    let k = (fit.0 as f32 / w as f32).min(fit.1 as f32 / h as f32).min(1.0);
    let small = image::imageops::thumbnail(&img, ((w as f32 * k) as u32).max(1), ((h as f32 * k) as u32).max(1));
    let mut pm = Pixmap::new(small.width(), small.height()).ok_or("no room")?;
    for (d, s) in pm.data_mut().chunks_exact_mut(4).zip(small.chunks_exact(4)) {
        // Premultiplied already, but shrinking can leave a colour a hair above its alpha.
        let a = s[3];
        d.copy_from_slice(&[s[0].min(a), s[1].min(a), s[2].min(a), a]);
    }
    Ok(pm)
}
