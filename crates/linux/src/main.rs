//! BetterBottomBar: a bar of glass islands with plugins, on KDE Plasma under Wayland.
//!
//! One layer-shell surface per screen holds the whole bar. KWin blurs what is behind the islands (ext-background-effect); the program paints the
//! tint, rim, shadow and content itself, and sleeps whenever nothing moves.

mod bar;
mod cli;
mod desk;
mod dock;
mod menu;
mod outline;
mod paint;
mod panel;
mod plugs;
mod popup;
mod preview;
mod sources;
mod tasks;
mod theme;
mod trim;

use bar::{Act, Built, Draw, Spot, Task, View};
use bbb_core::color::Palette;
use bbb_core::config::{BarStyle, Config, Form, Island, Rgb, Theme};
use bbb_core::{rect, Rect};
use bbb_motion::{Animated, Motion};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, FrameCallbackData, Region},
    delegate_registry,
    dispatch2::Dispatch2,
    output::{OutputHandler, OutputState},
    reexports::{
        calloop::{self, EventLoop},
        calloop_wayland_source::WaylandSource,
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        pointer::{cursor_shape::CursorShapeManager, PointerEvent, PointerEventKind, PointerHandler},
        Capability, SeatHandler, SeatState,
    },
    shell::{
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure},
        WaylandSurface,
    },
    shm::{slot::SlotPool, Shm, ShmHandler},
};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;
use wayland_client::{
    globals::registry_queue_init,
    protocol::{wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
    Connection, QueueHandle,
};
use wayland_protocols::ext::background_effect::v1::client::{
    ext_background_effect_manager_v1::{self, ExtBackgroundEffectManagerV1},
    ext_background_effect_surface_v1::{self, ExtBackgroundEffectSurfaceV1},
};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::{Shape as Cursor, WpCursorShapeDeviceV1};

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
const BTN_MIDDLE: u32 = 0x112;
/// Edge lights move this often, and no more: a screen of 240 Hz would have them cost eight times as much.
const LIGHT: Duration = Duration::from_millis(33);

/// One screen's bar.
struct Out {
    output: wl_output::WlOutput,
    layer: LayerSurface,
    pool: Option<SlotPool>,
    effect: Option<ExtBackgroundEffectSurfaceV1>,
    w: u32,
    h: u32,
    scale: i32,
    configured: bool,
    dirty: bool,
    waiting: bool,
    spots: Vec<Spot>,
    shape: Shape,
    /// The bar without its edge lights, while nothing but those changes.
    still: Option<Still>,
    /// When the edge lights were last painted.
    lit: Instant,
}

/// A painted bar and where its edge lights go.
struct Still {
    pm: Pixmap,
    rims: Vec<Rim>,
}

/// One island's edge, for the lights that run around it.
struct Rim {
    island: Island,
    r: Rect,
    form: outline::Outline,
    wide: f32,
    /// How far along the bar it is, so neighbours are not in step.
    ahead: f32,
}

pub struct App {
    registry: RegistryState,
    seats: SeatState,
    outputs: OutputState,
    compositor: CompositorState,
    layers: LayerShell,
    shm: Shm,
    effects: Option<ExtBackgroundEffectManagerV1>,
    cursor: Option<CursorShapeManager>,
    cursor_dev: Option<WpCursorShapeDeviceV1>,
    pointer: Option<wl_pointer::WlPointer>,
    outs: Vec<Out>,
    try_mode: bool,

    cfg: Config,
    pal: Palette,
    motion: Motion,
    /// When the edge lights started, so their phase does not jump.
    lit: Instant,
    fonts: paint::Fonts,
    cache: paint::Cache,
    icons: desk::Icons,
    apps: desk::Apps,
    pins: Vec<String>,
    name: String,
    pub windows: tasks::Windows,
    stats: sources::Stats,
    sound: Option<sources::Sound>,
    cpu: Vec<f32>,
    track: Option<sources::Track>,
    media: std::sync::mpsc::Sender<sources::MediaCmd>,

    widths: HashMap<Island, Animated>,
    /// One, or two while apps are stacked because they do not fit.
    apps_rows: u32,
    anims: HashMap<String, Animated>,
    hover: Option<(usize, String)>,
    pressed: Option<String>,
    at: Option<(usize, f32, f32)>,
    /// Apps that were started and whose window has not come yet: they bounce.
    starting: HashMap<String, Instant>,
    resizing: Option<dock::Resize>,
    scaling: Option<Scaling>,
    /// While an island is dragged sideways: which one, and the centres of the islands when the drag began.
    reorder: Option<(Island, Vec<(Island, f32)>)>,
    /// Fire 2012 heat along each island, kept from one frame to the next.
    heats: HashMap<Island, Vec<u8>>,
    /// How many steps that fire has burnt.
    burnt: u32,
    enter_serial: u32,
    cursor_now: Option<Cursor>,
    dock_pointer: f32,
    /// Menus: the xdg shell they are popups of, the seat that grabs for them, the one open.
    xdg: Option<smithay_client_toolkit::shell::xdg::XdgShell>,
    seat: Option<wl_seat::WlSeat>,
    menu: Option<menu::Menu>,
    last_menu_at: Option<(usize, (f32, f32), u32)>,
    qh: Option<QueueHandle<App>>,
    /// Screens came, went or were chosen: the bars have to follow.
    screens_changed: bool,
    /// Shift is held; the windows of the app under the pointer, and their pictures.
    shift: bool,
    alt: bool,
    keyboard: Option<wayland_client::protocol::wl_keyboard::WlKeyboard>,
    preview: Option<preview::Preview>,
    /// What a plugin opened; the click one may come from; the one whose button was just pressed to fold it.
    panel: Option<panel::Open>,
    panel_asked: Option<panel::Asked>,
    panel_shut: Option<(String, String)>,
    pictures: HashMap<String, Option<Pixmap>>,
    plugs: plugs::Plugs,
    tx: calloop::channel::Sender<sources::Msg>,
    /// Scrolling that has not yet come to a notch of the wheel.
    turned: (String, f64),
    /// The last button press, which a popup needs to take the pointer.
    press_serial: u32,
    restart: bool,
    exit: bool,
}

impl App {
    /// Something on the bar has to be drawn again.
    pub fn changed(&mut self) {
        for o in &mut self.outs {
            o.dirty = true;
        }
    }

    /// Everything on the bar at once: the size setting times the free scale.
    pub fn zoom(&self) -> f32 {
        (self.cfg.general.size.factor() * self.cfg.look.scale).clamp(0.4, 3.5)
    }

    /// An island's own height, on top of the zoom.
    fn island_height(&self, i: Island) -> f32 {
        self.cfg.bar.heights.get(i.key()).or_else(|| self.cfg.bar.sizes.get(i.key())).copied().unwrap_or(1.0)
    }
    /// An island's own length, on top of the zoom.
    fn island_length(&self, i: Island) -> f32 {
        self.cfg.bar.lengths.get(i.key()).or_else(|| self.cfg.bar.sizes.get(i.key())).copied().unwrap_or(1.0)
    }
    fn islands_shown(&self) -> Vec<Island> {
        self.cfg.bar.order.iter().copied().filter(|i| i.plugin_id().is_none_or(|id| self.plugs.visible(id) && !self.is_guest(id))).collect()
    }
    /// Whether this plugin is drawn inside an island that is there.
    fn is_guest(&self, id: &str) -> bool {
        self.cfg.bar.inside.get(id).and_then(|k| Island::from_key(k)).is_some_and(|i| self.cfg.bar.order.contains(&i) && i.plugin_id().is_none_or(|h| self.plugs.visible(h)))
    }
    /// The strip the islands sit in, in bar units: the tallest of them and a margin.
    fn strip(&self) -> f32 {
        let tallest = self.islands_shown().iter().map(|i| (bar::base_h(*i, self.apps_rows) + 2.0 * theme::frame(&self.cfg)) * self.island_height(*i)).fold(0.0, f32::max);
        tallest + bar::MARGIN * 2.0 - 4.0
    }
    fn islands_height(&self) -> f32 {
        self.strip() + bar::headroom(self.cfg.bar.magnify, self.cfg.bar.magnified) * self.island_height(Island::Apps)
    }

    /// How tall the surface is, in logical pixels.
    fn surface_height(&self) -> u32 {
        let units = match self.cfg.bar.style {
            // While the separator is dragged, room for the largest size, so the surface need not follow.
            BarStyle::Dock => dock::height(&self.cfg.dock, if self.resizing.is_some() { 128.0 } else { self.cfg.dock.tile as f32 }),
            BarStyle::Islands => self.islands_height(),
        };
        // While a drag resizes, the surface only grows, so it need not follow every step.
        if let Some(sc) = self.scaling.filter(|s| s.moved) {
            return sc.max_h.max((units * self.zoom()).ceil() as u32);
        }
        (units * self.zoom()).ceil() as u32
    }

    fn exclusive(&self) -> i32 {
        if !self.cfg.bar.reserve_space || self.try_mode {
            return 0;
        }
        if let Some(s) = self.scaling.filter(|s| s.moved) {
            return s.exclusive;
        }
        let units = match self.cfg.bar.style {
            BarStyle::Dock => dock::reserved(&self.cfg.dock, self.dock_tile()),
            BarStyle::Islands => self.strip(),
        };
        (units * self.zoom()).round() as i32
    }

    /// The size or the style changed: every screen's surface takes its new height.
    fn fit_layers(&mut self) {
        let (h, ex) = (self.surface_height(), self.exclusive());
        for o in &mut self.outs {
            o.layer.set_size(0, h);
            o.layer.set_exclusive_zone(ex);
            o.shape = Shape::default();
            o.pool = None;
            o.dirty = true;
            o.layer.commit();
        }
    }

    /// The config file was written, by hand or by `betterbottombar --scale` and the like.
    fn reload(&mut self) {
        let mut cfg = Config::load(&config_path());
        cfg.repair();
        if cfg == self.cfg {
            return;
        }
        self.pal = desk::palette(&cfg);
        self.motion = motion_of(&cfg);
        self.pins = pins(&cfg, &self.apps);
        self.cfg = cfg;
        self.cache.clear();
        self.widths.clear();
        self.screens_changed = true;
        self.fit_layers();
    }

    /// The connected screens from left to right, with their connectors.
    pub fn screens(&self) -> Vec<(wl_output::WlOutput, String, String)> {
        let mut v: Vec<_> = self.outputs.outputs().filter_map(|o| self.outputs.info(&o).map(|i| (o, i))).collect();
        v.sort_by_key(|(_, i)| i.logical_position.unwrap_or(i.location));
        v.into_iter()
            .map(|(o, i)| {
                let name = i.name.clone().unwrap_or_else(|| i.id.to_string());
                let model = if i.model.trim().is_empty() { "Monitor".to_string() } else { i.model.trim().to_string() };
                (o, name, model)
            })
            .collect()
    }

    /// The connectors of the screens the bar belongs on now. Never none: if all that were chosen are
    /// gone, it takes the first there is, or there would be no bar to choose others from.
    pub fn screens_wanted(&self) -> Vec<String> {
        let all: Vec<String> = self.screens().into_iter().map(|s| s.1).collect();
        let b = &self.cfg.bar;
        let v: Vec<String> = match (b.screens.is_empty(), b.all_screens) {
            (true, true) => return all,
            (true, false) => vec![],
            _ => all.iter().filter(|n| b.screens.contains(n)).cloned().collect(),
        };
        if v.is_empty() {
            all.into_iter().take(1).collect()
        } else {
            v
        }
    }

    /// Bars appear on screens that want one and leave the others.
    fn sync_screens(&mut self, qh: &QueueHandle<Self>) {
        self.screens_changed = false;
        let wanted = self.screens_wanted();
        let screens: Vec<_> = self.screens().into_iter().filter(|s| wanted.contains(&s.1)).map(|s| s.0).collect();
        let menu_on = self.last_menu_at.and_then(|m| self.outs.get(m.0)).map(|o| o.output.clone());
        if self.outs.iter().any(|o| !screens.contains(&o.output)) {
            // A menu hangs on its bar and has to go first; whatever the pointer was doing there ends.
            if menu_on.as_ref().is_some_and(|m| !screens.contains(m)) {
                self.close_menu();
            }
            self.hover_to(None);
            self.at = None;
            self.pressed = None;
            self.scaling = None;
            self.reorder = None;
            self.resizing = None;
            self.outs.retain(|o| {
                let stays = screens.contains(&o.output);
                if let (false, Some(e)) = (stays, &o.effect) {
                    e.destroy();
                }
                stays
            });
            self.last_menu_at = self.last_menu_at.and_then(|(_, at, serial)| Some((self.outs.iter().position(|o| Some(&o.output) == menu_on.as_ref())?, at, serial)));
        }
        for s in screens {
            if !self.outs.iter().any(|o| o.output == s) {
                self.add_bar(qh, s);
            }
        }
    }

    fn add_bar(&mut self, qh: &QueueHandle<Self>, output: wl_output::WlOutput) {
        let scale = self.outputs.info(&output).map_or(1, |i| i.scale_factor);
        let surface = self.compositor.create_surface(qh);
        let layer = self.layers.create_layer_surface(qh, surface, Layer::Top, Some("betterbottombar"), Some(&output));
        // Only the bottom edge so far: the icons stand on it and grow upwards.
        layer.set_anchor(Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        layer.set_size(0, self.surface_height());
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.set_exclusive_zone(self.exclusive());
        layer.wl_surface().set_buffer_scale(scale);
        let effect = self.effects.as_ref().map(|m| m.get_background_effect(layer.wl_surface(), qh, Fx));
        layer.commit();
        self.outs.push(Out {
            output,
            layer,
            pool: None,
            effect,
            w: 0,
            h: 0,
            scale,
            configured: false,
            dirty: true,
            waiting: false,
            spots: vec![],
            shape: Shape::default(),
            still: None,
            lit: Instant::now(),
        });
    }

    fn view_tasks(&self) -> Vec<Task> {
        let mut out: Vec<Task> = vec![];
        for id in &self.pins {
            if let Some(a) = self.apps.all.get(id) {
                out.push(Task { id: id.clone(), name: a.name.clone(), icon: a.icon.clone(), windows: vec![], active: false, alert: false });
            }
        }
        for uuid in &self.windows.order {
            let Some(w) = self.windows.all.get(uuid) else { continue };
            if !w.shown() {
                continue;
            }
            let app = self.apps.for_window(&w.app_id);
            let id = app.map_or(w.app_id.clone(), |a| a.id.clone());
            if self.cfg.bar.hidden_apps.contains(&id) {
                continue;
            }
            let i = match out.iter().position(|t| t.id == id) {
                Some(i) => i,
                None => {
                    let icon = app.map(|a| a.icon.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| if w.icon.is_empty() { w.app_id.clone() } else { w.icon.clone() });
                    out.push(Task { id: id.clone(), name: app.map_or(w.title.clone(), |a| a.name.clone()), icon, windows: vec![], active: false, alert: false });
                    out.len() - 1
                }
            };
            let t = &mut out[i];
            t.windows.push(uuid.clone());
            t.active |= w.state & tasks::ACTIVE != 0;
            t.alert |= w.state & tasks::DEMANDS_ATTENTION != 0;
        }
        out
    }

    fn local_now(&self) -> i64 {
        let t = unsafe { libc::time(std::ptr::null_mut()) };
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        unsafe { libc::localtime_r(&t, &mut tm) };
        t as i64 + tm.tm_gmtoff as i64
    }

    fn act(&mut self, act: Act, button: u32) {
        match act {
            Act::Start => start_menu(),
            Act::Mute => sources::set_volume(None),
            Act::PlayPause => {
                let _ = self.media.send(sources::MediaCmd::PlayPause);
            }
            Act::App(id) => {
                let tasks = self.view_tasks();
                let Some(t) = tasks.iter().find(|t| t.id == id) else { return };
                if t.windows.is_empty() || button == BTN_MIDDLE {
                    if t.windows.is_empty() {
                        self.apps.launch(&id);
                    } else {
                        self.apps.new_window(&id);
                    }
                    self.starting.insert(id.clone(), Instant::now());
                    return self.changed();
                }
                let active = self.windows.active().map(str::to_string);
                match active.as_ref().and_then(|a| t.windows.iter().position(|w| w == a)) {
                    Some(_) if t.windows.len() == 1 => self.windows.minimize(&t.windows[0]),
                    Some(i) => self.windows.activate(&t.windows[(i + 1) % t.windows.len()]),
                    None => {
                        for w in &t.windows {
                            self.windows.activate(w);
                        }
                    }
                }
            }
            Act::Open(what) => {
                if !(what == "trash:/" && desk::run_app(&["kioclient", "exec", "trash:/"])) {
                    desk::run_app(&["xdg-open", &what]);
                }
            }
            Act::Plugin { id, part } => {
                if button == BTN_LEFT {
                    if !self.panel_asked(&id, &part) {
                        self.plugs.click(&id, &part);
                    }
                }
            }
            Act::More => self.open_more(),
            Act::None => {}
        }
    }

    fn scroll(&mut self, key: &str, dy: f64) {
        if let Some((id, part)) = key.strip_prefix("plugin:").and_then(|k| k.split_once('/')) {
            // Wheels send 15 a notch, touchpads many small steps.
            if self.turned.0 != key || self.turned.1.signum() != dy.signum() {
                self.turned = (key.to_string(), 0.0);
            }
            self.turned.1 += dy;
            let n = (self.turned.1 / 15.0).trunc();
            if n != 0.0 {
                self.turned.1 -= n * 15.0;
                self.plugs.scroll(id, part, -(n as i32).clamp(-5, 5));
            }
            return;
        }
        if key == "volume" && dy.abs() > 0.5 {
            // Up is louder, as on every other volume control.
            sources::set_volume(Some(if dy < 0.0 { 0.05 } else { -0.05 }));
        } else if key.starts_with("pill") && dy.abs() > 0.5 {
            let _ = self.media.send(if dy > 0.0 { sources::MediaCmd::Next } else { sources::MediaCmd::Previous });
        }
    }

    fn hover_to(&mut self, now: Option<(usize, String)>) {
        if now == self.hover {
            return;
        }
        let t = Instant::now();
        let spring = self.motion.follow();
        if let Some((_, k)) = &self.hover {
            self.anims.entry(k.clone()).or_insert_with(|| Animated::new(0.0)).go(t, 0.0, spring);
        }
        if let Some((_, k)) = &now {
            self.anims.entry(k.clone()).or_insert_with(|| Animated::new(0.0)).go(t, 1.0, spring);
        }
        self.hover = now;
        self.changed();
    }

    fn moving(&self, now: Instant) -> bool {
        self.anims.values().any(|a| !a.settled(now)) || self.widths.values().any(|a| !a.settled(now)) || (self.bounces() && !self.starting.is_empty())
    }

    /// Whether lights run around the islands, and have to be painted again and again.
    fn lights_run(&self) -> bool {
        self.cfg.bar.style == BarStyle::Islands && self.cfg.look.edge_lights != Rgb::Off && !self.motion.reduced
    }

    /// How long until a screen that can be drawn on is due its next light. One that is covered or off is
    /// not waited for: its frame callback comes once it shows again.
    fn lights_due(&self, now: Instant) -> Option<Duration> {
        if !self.lights_run() {
            return None;
        }
        self.outs.iter().filter(|o| o.configured && !o.waiting).map(|o| LIGHT.saturating_sub(now.duration_since(o.lit))).min()
    }

    /// Lets the fire burn on to where it is by now.
    fn burn(&mut self, now: Instant) {
        if self.cfg.look.edge_lights != Rgb::Fire {
            self.heats.clear();
            self.burnt = 0;
            return;
        }
        let due = (now.duration_since(self.lit).as_secs_f32() * self.cfg.look.edge_speed * 30.0) as u32;
        // After a pause it does not make up for what it missed.
        let steps = if self.motion.reduced { 0 } else { due.wrapping_sub(self.burnt).min(6) };
        for (n, i) in self.islands_shown().into_iter().enumerate() {
            // A new one burns long enough to have caught.
            let fresh = !self.heats.contains_key(&i);
            let heat = self.heats.entry(i).or_insert_with(|| vec![0; 40]);
            for s in 0..if fresh { 90 } else { steps } {
                paint::step_fire(heat, due.wrapping_add(s).wrapping_mul(31).wrapping_add(n as u32 * 7919));
            }
        }
        self.burnt = due;
    }

    /// The lights around every island, on top of what `pm` holds.
    fn paint_lights(&mut self, pm: &mut Pixmap, k: f32, rims: &[Rim], now: Instant) {
        // One lap of the rainbow every few seconds; reduced motion holds the pattern still.
        let speed = if self.motion.reduced { 0.0 } else { self.cfg.look.edge_speed };
        let phase = now.duration_since(self.lit).as_secs_f32() * speed * 0.18;
        let mut p = paint::Painter { pm, k, fonts: &mut self.fonts, cache: &mut self.cache };
        for e in rims {
            let heat = self.heats.get(&e.island).map(Vec::as_slice).unwrap_or(&[]);
            p.edge_lights(e.r, e.form, phase + e.ahead, self.cfg.look.edge_lights, e.wide, self.pal.rim, self.pal.accent, heat);
        }
    }

    fn bounces(&self) -> bool {
        self.cfg.dock.bounce && !self.motion.reduced
    }

    /// How high an app that is starting is in its bounce, 0 on the ground to 1 at the top.
    fn bounce(&self, id: &str, now: Instant) -> f32 {
        let Some(t) = self.starting.get(id).filter(|_| self.bounces()) else { return 0.0 };
        let ph = (now.duration_since(*t).as_secs_f32() / BOUNCE).fract();
        4.0 * ph * (1.0 - ph)
    }

    /// Ends the bouncing of apps whose window is there, or never came, as they touch the ground.
    fn land(&mut self, now: Instant) {
        if self.starting.is_empty() {
            return;
        }
        let open: Vec<String> = self.view_tasks().into_iter().filter(|t| !t.windows.is_empty()).map(|t| t.id).collect();
        let before = self.starting.len();
        self.starting.retain(|id, t| {
            let n = now.duration_since(*t).as_secs_f32() / BOUNCE;
            n < 12.0 && !(n >= 1.0 && n.fract() < 0.12 && open.contains(id))
        });
        if self.starting.len() != before {
            self.changed();
        }
    }

    /// Draws every screen that needs it and has a frame to draw in.
    fn flush(&mut self, qh: &QueueHandle<Self>) {
        if self.screens_changed {
            self.sync_screens(qh);
        }
        let now = Instant::now();
        let moving = self.moving(now);
        self.land(now);
        if self.cfg.bar.style == BarStyle::Islands {
            self.settle_app_rows();
        }
        // Anything still settling keeps its screen drawing until it has.
        for i in 0..self.outs.len() {
            let o = &self.outs[i];
            if !o.configured || o.waiting {
                continue;
            }
            if o.dirty || moving {
                self.draw(i, qh, false);
            } else if self.lights_run() && now.duration_since(o.lit) >= LIGHT {
                self.draw(i, qh, true);
            }
        }
        self.draw_menu();
        self.draw_preview();
        self.draw_panel();
    }

    /// Draws a screen's bar; with `lights` only its edge lights have moved since the last time.
    fn draw(&mut self, oi: usize, qh: &QueueHandle<Self>, lights: bool) {
        let now = Instant::now();
        let debug = std::env::var_os("BBB_DEBUG").is_some();
        let (lw, scale) = (self.outs[oi].w as f32, self.outs[oi].scale.max(1));
        // Everything is laid out in bar units; `z` turns them into logical pixels, `k` into the buffer's.
        let z = self.zoom();
        let lh = self.surface_height();
        let k = scale as f32 * z;
        let (w, h) = (lw / z, lh as f32 / z);
        let (pw, ph) = ((lw * scale as f32) as u32, lh * scale as u32);
        self.burn(now);
        let still = self.outs[oi].still.take().filter(|s| lights && (s.pm.width(), s.pm.height()) == (pw.max(1), ph.max(1)));
        let pm = if let Some(s) = still {
            let mut pm = s.pm.clone();
            self.paint_lights(&mut pm, k, &s.rims, now);
            self.outs[oi].still = Some(s);
            pm
        } else {
            let Some(mut pm) = Pixmap::new(pw.max(1), ph.max(1)) else { return };
            let (spots, shape, rims) = match self.cfg.bar.style {
                BarStyle::Dock => {
                    let (spots, shape) = self.paint_dock(oi, &mut pm, k, w, h, now);
                    (spots, shape, vec![])
                }
                BarStyle::Islands => self.paint_islands(&mut pm, k, w, h, now),
            };
            if !rims.is_empty() {
                let bare = self.lights_run().then(|| pm.clone());
                self.paint_lights(&mut pm, k, &rims, now);
                self.outs[oi].still = bare.map(|pm| Still { pm, rims });
            }
            let o = &mut self.outs[oi];
            if o.shape != shape {
                set_regions(&self.compositor, o, &shape, z);
                o.shape = shape;
            }
            o.spots = spots;
            o.dirty = false;
            pm
        };

        let o = &mut self.outs[oi];
        o.lit = now;
        let pool = o.pool.get_or_insert_with(|| SlotPool::new((pw * ph * 4) as usize, &self.shm).expect("shared memory"));
        let Ok((buffer, canvas)) = pool.create_buffer(pw as i32, ph as i32, pw as i32 * 4, wl_shm::Format::Argb8888) else { return };
        to_wayland(canvas, &pm);
        let surf = o.layer.wl_surface();
        surf.set_buffer_scale(scale);
        surf.damage_buffer(0, 0, pw as i32, ph as i32);
        surf.frame(qh, FrameCallbackData(surf.clone()));
        o.waiting = true;
        let _ = buffer.attach_to(surf);
        o.layer.commit();
        if debug {
            eprintln!("betterbottombar: screen {oi} drawn in {:?}", now.elapsed());
        }
    }

    /// Height follows the apps: two rows only when that option is on and they do not fit.
    fn settle_app_rows(&mut self) {
        let mut rows = 1;
        if self.cfg.bar.two_rows {
            let z = self.zoom();
            let screens: Vec<(f32, f32)> = self.outs.iter().filter(|o| o.configured && o.w > 0).map(|o| (o.w as f32 / z, o.scale.max(1) as f32 * z)).collect();
            for (w, k) in screens {
                rows = rows.max(self.measure_islands(k, w).3);
            }
        }
        if rows != self.apps_rows {
            self.apps_rows = rows;
            self.fit_layers();
        }
    }

    /// Measure the islands, then tighten or stack the apps until the row fits.
    fn measure_islands(&mut self, k: f32, w: f32) -> (Vec<(Island, Built)>, HashMap<Island, f32>, f32, u32) {
        let tasks = self.view_tasks();
        let order = self.islands_shown();
        let sizes: HashMap<Island, f32> = order.iter().map(|i| (*i, self.island_length(*i))).collect();
        let heights: HashMap<Island, f32> = order.iter().map(|i| (*i, self.island_height(*i))).collect();
        let gap = self.cfg.bar.gap;
        let mut built: Vec<(Island, Built)> = vec![];
        let mut slot = bar::SLOT;
        let mut apps_shown: Vec<usize> = (0..tasks.len()).collect();
        let mut rows = 1u32;
        // What is open stays; pins that are not make room for it.
        let matters: Vec<u8> = tasks.iter().map(|t| if t.active { 0 } else { 2 - (!t.windows.is_empty() || self.starting.contains_key(&t.id)) as u8 }).collect();
        let player_icon = self.track.as_ref().and_then(|t| self.apps.all.get(&t.app).or_else(|| self.apps.for_window(&t.app))).map(|a| a.icon.clone()).unwrap_or_default();
        for pass in 0..3 {
            let view = View {
                cfg: &self.cfg,
                pal: self.pal,
                stats: &self.stats,
                sound: self.sound,
                cpu: &self.cpu,
                track: self.track.as_ref(),
                tasks: &tasks,
                apps_shown: &apps_shown,
                slot,
                apps_rows: rows,
                local: self.local_now(),
                name: &self.name,
                player_icon: &player_icon,
                plugins: &self.plugs,
                installed: &self.apps,
            };
            built = order.iter().map(|i| (*i, bar::build(&view, &mut self.fonts, &mut self.icons, k * heights[i], *i))).collect();
            let total: f32 = built.iter().map(|b| b.1.w * sizes[&b.0] + gap).sum::<f32>() - gap;
            if total <= w - 2.0 * bar::MARGIN || pass == 2 {
                break;
            }
            let others = total - built.iter().find(|b| b.0 == Island::Apps).map_or(0.0, |b| b.1.w * sizes[&b.0]);
            let room = (w - 2.0 * bar::MARGIN - others) / sizes.get(&Island::Apps).copied().unwrap_or(1.0);
            // Comfortable icons that do not fit one row stack, when that is allowed, before anything is squeezed or hidden.
            if self.cfg.bar.two_rows && rows == 1 {
                rows = 2;
                slot = bar::SLOT;
                apps_shown = (0..tasks.len()).collect();
                continue;
            }
            if rows == 1 {
                // Closer together first; only then are some left out.
                slot = ((room - 10.0) / (tasks.len() + 1) as f32).clamp(bar::TIGHT, bar::SLOT);
                apps_shown = bbb_core::layout::keep(&matters, bbb_core::layout::fit_apps(tasks.len() + 1, slot, 10.0, room + 0.1).saturating_sub(1));
            } else {
                let more = apps_shown.len() < tasks.len();
                let n = 1 + apps_shown.len() + more as usize;
                let cols = n.div_ceil(rows as usize).max(1);
                let chrome = built.iter().find(|b| b.0 == Island::Apps).map_or(10.0, |b| (b.1.w - cols as f32 * slot).max(0.0));
                let count = tasks.len() + 1;
                let cols_at = |s: f32| ((room - chrome) / s).floor().max(1.0) as usize;
                if cols_at(bar::SLOT) * 2 >= count {
                    slot = bar::SLOT;
                    apps_shown = (0..tasks.len()).collect();
                } else if cols_at(bar::TIGHT) * 2 >= count {
                    let need = count.div_ceil(2);
                    slot = ((room - chrome) / need as f32).clamp(bar::TIGHT, bar::SLOT);
                    apps_shown = (0..tasks.len()).collect();
                } else {
                    slot = bar::TIGHT;
                    apps_shown = bbb_core::layout::keep(&matters, bbb_core::layout::fit_apps_rows(count, slot, chrome, room + 0.1, 2).saturating_sub(1));
                }
            }
        }
        (built, sizes, slot, rows)
    }

    /// The islands side by side. Their edge lights are left to paint, unless an icon has grown over them:
    /// then they are under it already.
    fn paint_islands(&mut self, pm: &mut Pixmap, k: f32, w: f32, h: f32, now: Instant) -> (Vec<Spot>, Shape, Vec<Rim>) {
        let (mut built, sizes, _, rows) = self.measure_islands(k, w);
        if rows != self.apps_rows {
            self.apps_rows = rows;
        }
        let heights: HashMap<Island, f32> = built.iter().map(|(i, _)| (*i, self.island_height(*i))).collect();
        let gap = self.cfg.bar.gap;
        // Widths move on springs, so an island that grows pushes the others aside smoothly.
        let mut items = vec![];
        for (i, b) in &built {
            let bw = b.w * sizes[i];
            let a = self.widths.entry(*i).or_insert_with(|| Animated::new(bw));
            if (a.target() - bw).abs() > 0.5 {
                // Resizing by hand follows the pointer; content changing its width moves on a spring.
                let spring = if self.scaling.is_some_and(|s| s.moved) {
                    None
                } else if bw > a.target() {
                    self.motion.panel()
                } else {
                    self.motion.retreat()
                };
                a.go(now, bw, spring);
            }
            items.push(bbb_core::layout::Item { kind: *i, w: a.value(now).round() });
        }
        // Slanted ones side by side lean into each other's room, so the space between them is the gap too.
        let lean: Vec<f32> = built.iter().map(|(i, b)| b.outline().lean() * sizes[i] / 2.0).collect();
        let over: Vec<(f32, f32)> = (0..lean.len())
            .map(|n| {
                let with = |m: Option<&f32>| if m.is_some_and(|l| *l > 0.0) { lean[n].min(items[n].w / 3.0) } else { 0.0 };
                (with(n.checked_sub(1).and_then(|m| lean.get(m))), with(lean.get(n + 1)))
            })
            .collect();
        for (i, (a, b)) in items.iter_mut().zip(&over) {
            i.w -= a + b;
        }
        let placed = bbb_core::layout::row(&items, w, gap);
        let strip = self.strip();
        let middle = h - strip / 2.0;

        let mut spots = vec![];
        let mut shape = Shape::default();
        let pal = self.pal;
        let mut sprites = vec![];
        let mut rims = vec![];
        let lifts: HashMap<String, f32> = self.starting.keys().map(|id| (id.clone(), self.bounce(id, now))).collect();
        {
            let mut p = paint::Painter { pm, k, fonts: &mut self.fonts, cache: &mut self.cache };
            for ((slot, (left, right)), (id, b)) in placed.iter().zip(&over).zip(&mut built) {
                let pl = rect(slot.x - left, 0.0, slot.w + left + right, 0.0);
                let sz = heights[id];
                let len = sizes[id];
                b.stretch_x(len / sz.max(0.01));
                let ih = b.full() * sz;
                let y = middle - ih / 2.0;
                let r = rect(pl.x, y, pl.w, ih);
                let form = b.outline();
                shape.blur.push((r, form.scaled(sz)));
                shape.input.push(r);
                shape.islands.push((*id, rect(slot.x, y, slot.w, ih)));
                p.panel(r, form.scaled(sz), pal.tint, pal.rim, None, 1.0, theme::trim(&self.cfg, sz));
                // The content is drawn into the island's own picture, so it is cut at its edge while it grows.
                let Some(mut inner) = Pixmap::new((pl.w * k).ceil().max(1.0) as u32, (ih * k).ceil().max(1.0) as u32) else { continue };
                {
                    // Drawn in the island's own units, at its own size.
                    let mut ip = paint::Painter { pm: &mut inner, k: k * sz, fonts: &mut *p.fonts, cache: &mut *p.cache };
                    for s in &b.spots {
                        let sr = s.r.offset(0.0, b.frame);
                        let v = self.anims.get(&s.key).map_or(0.0, |a| a.value(now));
                        if s.glow && v > 0.01 {
                            let c = pal.glow.alpha(pal.glow.a * 2.2 * v);
                            // What is as round as its bubble takes the bubble's form instead.
                            if s.radius >= s.r.h / 2.0 && s.r.h >= 31.0 {
                                ip.fill_form(sr, form.inner(b.full(), s.r.h), c);
                            } else {
                                ip.fill(sr, s.radius, c);
                            }
                        }
                    }
                    bar::paint(&mut ip, b, (0.0, b.frame));
                }
                p.cover_at(&mut inner, r, form.scaled(sz));
                if self.cfg.look.edge_lights != Rgb::Off {
                    let mould = theme::trim(&self.cfg, sz).is_some();
                    let (inset, wide) = if mould { (1.6 * sz, 2.4 * sz) } else { (0.4 * sz, 1.5 * sz) };
                    let edge = rect(r.x + inset, r.y + inset, (r.w - 2.0 * inset).max(1.0), (r.h - 2.0 * inset).max(1.0));
                    rims.push(Rim { island: *id, r: edge, form: form.scaled(sz), wide, ahead: pl.x / 420.0 });
                }
                let at = |q: Rect| rect(pl.x + q.x * sz, y + (q.y + b.frame) * sz, q.w * sz, q.h * sz);
                for s in &b.spots {
                    spots.push(Spot { r: at(s.r), radius: s.radius * sz, ..s.clone() });
                }
                for s in &b.sprites {
                    sprites.push((s, at(s.r), sz));
                }
            }
            // The gaps between islands take a drag too, with a little of each neighbour to aim at.
            for pair in shape.islands.windows(2) {
                let (a, b) = (pair[0].1, pair[1].1);
                let hh = a.h.min(b.h);
                let g = rect(a.right() - 4.0, middle - hh / 2.0, b.x - a.right() + 8.0, hh);
                shape.gaps.push(g);
                shape.input.push(g);
            }
        }
        let over = sprites.iter().any(|(s, _, _)| lifts.contains_key(&s.key) || s.magnify && self.cfg.bar.magnify && self.anims.get(&s.key).is_some_and(|a| a.value(now) > 0.01));
        if over && !rims.is_empty() {
            self.paint_lights(pm, k, &rims, now);
            rims.clear();
        }
        {
            let mut p = paint::Painter { pm, k, fonts: &mut self.fonts, cache: &mut self.cache };
            // Icons above the glass: they grow towards the pointer and may leave the island to do it.
            for (s, r, sz) in sprites {
                let hover = self.anims.get(&s.key).map_or(0.0, |a| a.value(now));
                let press = self.anims.get(&format!("press:{}", s.key)).map_or(0.0, |a| a.value(now));
                let grow = if s.magnify && self.cfg.bar.magnify { 1.0 + (self.cfg.bar.magnified - 1.0) * hover } else { 1.0 } - 0.12 * press;
                // It stands on the ground: growing lifts its top, not its bottom.
                let lift = (grow - 1.0) * r.h / 2.0 + lifts.get(&s.key).copied().unwrap_or(0.0) * bar::BOUNCE * sz;
                let at = r.offset(0.0, -lift);
                match &s.draw {
                    Draw::Icon(img, big) => match big {
                        Some(b) if (grow - 1.0).abs() > 0.005 => p.image(b, at, grow, 1.0),
                        _ => p.image(img, at, grow, 1.0),
                    },
                    Draw::Mark => {
                        let m = at.center(r.w * grow, r.h * grow);
                        bar::mark(&mut p, m, &pal)
                    }
                    Draw::Letter(name) => {
                        let m = at.center(r.w * grow, r.h * grow);
                        p.fill(m, 7.0 * grow * sz, pal.accent);
                        let l: String = name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
                        p.text(&l, m, 14.0 * grow * sz, 700, pal.on_accent, 0.5);
                    }
                    Draw::Dot(c) => p.fill(r, r.h / 2.0, *c),
                }
            }
        }

        (spots, shape, rims)
    }

    fn spot_at(&self, oi: usize, x: f32, y: f32) -> Option<&Spot> {
        self.outs.get(oi)?.spots.iter().find(|s| s.r.contains(x, y))
    }
}

/// Seconds from the ground to the ground, as in cupertino-dock.
const BOUNCE: f32 = 0.66;

/// The islands being made larger or smaller by dragging the bar up or down.
#[derive(Clone, Copy, Debug)]
struct Scaling {
    /// What was grabbed: an island, or a gap between two.
    target: Grab,
    /// Logical pixels from the bottom of the screen, and bar units from the left, where the drag began.
    from_bottom: f32,
    from_x: f32,
    from_zoom: f32,
    /// The island's size or the gap, as it was.
    from_value: f32,
    /// Sideways or up and down, decided once the pointer has gone far enough to tell.
    sideways: bool,
    moved: bool,
    /// What windows keep clear of stays put until the drag ends; the surface only grows meanwhile.
    exclusive: i32,
    max_h: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Grab {
    Island(Island),
    Gap,
}

/// Where KWin blurs (rounded, traced in strips) and where clicks land, in bar units.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shape {
    pub blur: Vec<(Rect, outline::Outline)>,
    pub input: Vec<Rect>,
    /// The islands where they are drawn, and the spaces between them.
    pub islands: Vec<(Island, Rect)>,
    pub gaps: Vec<Rect>,
}

fn set_regions(compositor: &CompositorState, o: &Out, shape: &Shape, z: f32) {
    let Ok(input) = Region::new(compositor) else { return };
    let px = |v: f32| (v * z).round() as i32;
    for r in &shape.input {
        input.add(px(r.x), px(r.y), px(r.w), px(r.h));
    }
    set_blur(compositor, o.effect.as_ref(), shape, z);
    o.layer.wl_surface().set_input_region(Some(input.wl_region()));
}

/// tiny-skia keeps RGBA, Wayland wants BGRA in memory; both premultiplied.
fn to_wayland(canvas: &mut [u8], pm: &Pixmap) {
    for (d, s) in canvas.chunks_exact_mut(4).zip(pm.data().chunks_exact(4)) {
        d.copy_from_slice(&[s[2], s[1], s[0], s[3]]);
    }
}

fn set_blur(compositor: &CompositorState, effect: Option<&ExtBackgroundEffectSurfaceV1>, shape: &Shape, z: f32) {
    let Ok(blur) = Region::new(compositor) else { return };
    let px = |v: f32| (v * z).round() as i32;
    for (r, form) in &shape.blur {
        let rad = form.c * z;
        let (x, y, w, h) = (px(r.x), px(r.y), px(r.w), px(r.h));
        if !matches!(form.form, Form::Pill | Form::Rounded | Form::Square) {
            // Rows of the same width go together, so the region stays small.
            let rows: Vec<(i32, i32)> = form.scaled(z).rows(w as f32, h as f32, z).iter().map(|(a, b)| (a.round() as i32, b.round() as i32)).collect();
            let mut y0 = y;
            for same in rows.chunk_by(|a, b| a == b) {
                let n = same.len() as i32;
                blur.add(x + same[0].0, y0, (same[0].1 - same[0].0).max(0), n);
                y0 += n;
            }
            continue;
        }
        let radi = (rad.ceil() as i32).min(h / 2);
        blur.add(x, y + radi, w, (h - 2 * radi).max(0));
        for dy in 0..radi {
            let d = rad - dy as f32 - 0.5;
            let inset = (rad - (rad * rad - d * d).max(0.0).sqrt()).round() as i32;
            blur.add(x + inset, y + dy, w - 2 * inset, 1);
            blur.add(x + inset, y + h - 1 - dy, w - 2 * inset, 1);
        }
    }
    if let Some(e) = effect {
        e.set_blur_region(Some(blur.wl_region()));
    }
}

fn start_menu() {
    // The launcher of the Plasma panel (Kickoff or whatever replaced it), else KRunner.
    std::thread::spawn(|| {
        let Ok(c) = zbus::blocking::Connection::session() else { return };
        let ok = c.call_method(Some("org.kde.plasmashell"), "/PlasmaShell", Some("org.kde.PlasmaShell"), "activateLauncherMenu", &()).is_ok();
        if !ok {
            let _ = c.call_method(Some("org.kde.krunner"), "/App", Some("org.kde.krunner.App"), "toggleDisplay", &());
        }
    });
}

impl CompositorHandler for App {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &wl_surface::WlSurface, f: i32) {
        for o in &mut self.outs {
            if o.layer.wl_surface() == surface && o.scale != f {
                self.cache.clear();
                o.scale = f;
                o.pool = None;
                o.dirty = true;
            }
        }
    }
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &wl_surface::WlSurface, _: u32) {
        for o in &mut self.outs {
            if o.layer.wl_surface() == surface {
                o.waiting = false;
            }
        }
        self.panel_frame(surface);
    }
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, qh: &QueueHandle<Self>, output: wl_output::WlOutput) {
        let _ = (qh, output);
        self.screens_changed = true;
    }
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.screens_changed = true;
        let scale = self.outputs.info(&output).map_or(1, |i| i.scale_factor);
        for o in &mut self.outs {
            if o.output == output && o.scale != scale {
                o.scale = scale;
                o.pool = None;
                o.dirty = true;
            }
        }
    }
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        let _ = output;
        self.screens_changed = true;
    }
}

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        self.outs.retain(|o| &o.layer != layer);
    }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface, c: LayerSurfaceConfigure, _: u32) {
        for o in &mut self.outs {
            if &o.layer == layer {
                if o.w != c.new_size.0 {
                    o.pool = None;
                }
                o.w = c.new_size.0;
                o.h = c.new_size.1;
                o.configured = o.w > 0;
                o.dirty = true;
                o.waiting = false;
            }
        }
    }
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, cap: Capability) {
        if cap == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = Some(seat.get_keyboard(qh, preview::Keys));
        }
        if cap == Capability::Pointer && self.pointer.is_none() {
            self.seat = Some(seat.clone());
            if let Ok(p) = self.seats.get_pointer(qh, &seat) {
                self.cursor_dev = self.cursor.as_ref().map(|m| m.get_shape_device(&p, qh));
                self.pointer = Some(p);
            }
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, cap: Capability) {
        if cap == Capability::Keyboard {
            if let Some(k) = self.keyboard.take() {
                k.release();
            }
            self.shift = false;
            self.alt = false;
        }
        if cap == Capability::Pointer {
            if let Some(p) = self.pointer.take() {
                p.release();
            }
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl PointerHandler for App {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for e in events {
            if self.menu.as_ref().is_some_and(|m| m.popup.wl_surface() == &e.surface) {
                let (x, y) = (e.position.0 as f32, e.position.1 as f32);
                match e.kind {
                    PointerEventKind::Enter { serial } => {
                        self.enter_serial = serial;
                        self.cursor_now = None;
                        self.menu_pointer(x, y, None);
                    }
                    PointerEventKind::Motion { .. } => self.menu_pointer(x, y, None),
                    PointerEventKind::Press { serial, .. } => self.press_serial = serial,
                    PointerEventKind::Release { button, .. } => self.menu_pointer(x, y, Some(button)),
                    PointerEventKind::Leave { .. } => self.menu_pointer(-1.0, -1.0, None),
                    _ => {}
                }
                continue;
            }
            if self.preview.as_ref().is_some_and(|p| p.popup.wl_surface() == &e.surface) {
                let at = Some((e.position.0 as f32, e.position.1 as f32));
                match e.kind {
                    PointerEventKind::Enter { serial } => {
                        self.enter_serial = serial;
                        self.cursor_now = None;
                        self.preview_pointer(at, None);
                    }
                    PointerEventKind::Motion { .. } => self.preview_pointer(at, None),
                    PointerEventKind::Release { button, .. } => self.preview_pointer(at, Some(button)),
                    PointerEventKind::Leave { .. } => self.preview_pointer(None, None),
                    _ => {}
                }
                continue;
            }
            if self.panel_is(&e.surface) {
                let at = Some((e.position.0 as f32, e.position.1 as f32));
                match e.kind {
                    PointerEventKind::Enter { serial } => {
                        self.enter_serial = serial;
                        self.cursor_now = None;
                        self.panel_pointer(at, None);
                    }
                    PointerEventKind::Motion { .. } => self.panel_pointer(at, None),
                    PointerEventKind::Press { serial, .. } => self.press_serial = serial,
                    PointerEventKind::Release { button, .. } => self.panel_pointer(at, Some(button)),
                    PointerEventKind::Leave { .. } => self.panel_pointer(None, None),
                    _ => {}
                }
                continue;
            }
            let Some(oi) = self.outs.iter().position(|o| o.layer.wl_surface() == &e.surface) else { continue };
            // Into bar units, which everything is laid out in.
            let z = self.zoom();
            let (x, y) = (e.position.0 as f32 / z, e.position.1 as f32 / z);
            let from_bottom = self.outs[oi].h as f32 / z - y;
            let logical_bottom = self.outs[oi].h as f32 - e.position.1 as f32;
            if self.cfg.bar.style == BarStyle::Dock {
                // The field follows the pointer; the dock is drawn again wherever it goes.
                self.outs[oi].dirty = true;
            }
            match e.kind {
                PointerEventKind::Enter { serial } => {
                    self.enter_serial = serial;
                    self.cursor_now = None;
                    self.at = Some((oi, x, y));
                }
                PointerEventKind::Leave { .. } => {
                    self.at = None;
                    self.pressed = None;
                    if self.scaling.is_none() {
                        self.reorder = None;
                    }
                    self.hover_to(None);
                    continue;
                }
                PointerEventKind::Motion { .. } => {
                    self.at = Some((oi, x, y));
                    if self.scaling.is_some() {
                        self.drag_to(x, logical_bottom);
                    }
                    if let Some(r) = &mut self.resizing {
                        // Dragging the separator up makes everything larger, as in cupertino-dock.
                        r.live = (r.from_tile + (from_bottom - r.from_y)).clamp(24.0, 128.0);
                        self.changed();
                    }
                }
                PointerEventKind::Press { button, serial, .. } => {
                    self.press_serial = serial;
                    self.panel_press();
                    if button == BTN_RIGHT {
                        // A menu for what is under the pointer, opening above it.
                        let spot = self.spot_at(oi, x, y).cloned();
                        let island = self.outs[oi].shape.islands.iter().find(|(_, r)| r.contains(x, y)).map(|(i, r)| (*i, r.y));
                        let top = island.map_or(y, |(_, t)| t);
                        let (page, items) = self.menu_for(spot.as_ref().map(|s| &s.act), island.map(|i| i.0));
                        if let Some(qh) = self.qh.clone() {
                            self.open_menu(oi, page, items, (x, top), island.map(|i| i.0), serial, &qh);
                        }
                        continue;
                    }
                    if button == BTN_LEFT && self.cfg.bar.style == BarStyle::Dock && self.spot_at(oi, x, y).is_some_and(|s| s.key == "sep") {
                        let t = self.cfg.dock.tile as f32;
                        self.resizing = Some(dock::Resize { from_y: from_bottom, from_tile: t, live: t });
                        self.fit_layers();
                        continue;
                    }
                    if button == BTN_LEFT && self.cfg.bar.style == BarStyle::Islands {
                        let sh = &self.outs[oi].shape;
                        let target = if sh.gaps.iter().any(|g| g.contains(x, y)) { Some(Grab::Gap) } else { sh.islands.iter().find(|(_, r)| r.contains(x, y)).map(|(i, _)| Grab::Island(*i)) };
                        if let Some(target) = target {
                            let from_value = match target {
                                Grab::Island(i) => self.island_height(i),
                                Grab::Gap => self.cfg.bar.gap,
                            };
                            let (exclusive, max_h) = (self.exclusive(), self.surface_height());
                            self.reorder = None;
                            self.scaling = Some(Scaling { target, from_bottom: logical_bottom, from_x: x, from_zoom: self.zoom(), from_value, sideways: false, moved: false, exclusive, max_h });
                        }
                    }
                    if let Some(s) = self.spot_at(oi, x, y) {
                        let key = s.key.clone();
                        self.anims.entry(format!("press:{key}")).or_insert_with(|| Animated::new(0.0)).go(Instant::now(), 1.0, self.motion.feedback());
                        self.pressed = Some(key);
                        self.changed();
                    }
                    let _ = button;
                }
                PointerEventKind::Release { button, .. } => {
                    if let Some(sc) = self.scaling.take() {
                        self.reorder = None;
                        if sc.moved {
                            let _ = self.cfg.save(&config_path());
                            self.fit_layers();
                            continue;
                        }
                    }
                    if let Some(r) = self.resizing.take() {
                        self.cfg.dock.tile = r.live.round() as u32;
                        let _ = self.cfg.save(&config_path());
                        self.fit_layers();
                        let _ = button;
                        continue;
                    }
                    let spot = self.spot_at(oi, x, y).cloned();
                    if let Some(k) = self.pressed.take() {
                        self.anims.entry(format!("press:{k}")).or_insert_with(|| Animated::new(0.0)).go(Instant::now(), 0.0, self.motion.bounce());
                        self.changed();
                        if let Some(s) = spot.filter(|s| s.key == k) {
                            if button == BTN_LEFT || button == BTN_MIDDLE {
                                self.act(s.act, button);
                            }
                        }
                    }
                }
                PointerEventKind::Axis { vertical, .. } => {
                    if let Some(s) = self.spot_at(oi, x, y) {
                        let key = s.key.clone();
                        self.scroll(&key, vertical.absolute);
                    }
                }
            }
            let now = self.at.and_then(|(oi, x, y)| self.spot_at(oi, x, y).map(|s| (oi, s.key.clone())));
            self.hover_to(now);
        }
        self.preview_follow();
        self.update_cursor();
    }
}

impl App {
    /// The pointer moved while the button is held on an island or a gap.
    fn drag_to(&mut self, x: f32, logical_bottom: f32) {
        let Some(mut sc) = self.scaling else { return };
        let z = self.zoom();
        let (dx, dy) = ((x - sc.from_x) * z, logical_bottom - sc.from_bottom);
        if !sc.moved {
            if dx.abs().max(dy.abs()) <= 6.0 {
                return;
            }
            // A drag, not a click: whatever was pressed lets go.
            sc.moved = true;
            sc.sideways = dx.abs() > dy.abs() && matches!(sc.target, Grab::Gap | Grab::Island(_));
            self.scaling = Some(sc);
            if sc.sideways {
                if let (Grab::Island(i), Some((oi, _, _))) = (sc.target, self.at) {
                    let slots = self.outs.get(oi).map(|o| o.shape.islands.iter().map(|(id, r)| (*id, r.x + r.w / 2.0)).collect()).unwrap_or_default();
                    self.reorder = Some((i, slots));
                }
            }
            if let Some(k) = self.pressed.take() {
                self.anims.entry(format!("press:{k}")).or_insert_with(|| Animated::new(0.0)).go(Instant::now(), 0.0, self.motion.bounce());
            }
        }
        // 5 % steps keep the pictures of icons and glass to a few sizes.
        let step = |v: f32| (v * 20.0).round() / 20.0;
        match (sc.target, sc.sideways) {
            (Grab::Gap, true) => {
                // Right for wider, left for narrower, whichever gap was taken.
                let gap = (sc.from_value + dx / z).clamp(0.0, 64.0).round();
                if (gap - self.cfg.bar.gap).abs() > 0.1 {
                    self.cfg.bar.gap = gap;
                    self.changed();
                }
            }
            (Grab::Gap, false) => {
                // Up and down in a gap: everything at once, the top of the bar following the pointer.
                let strip = self.strip() * sc.from_zoom;
                let zoom = sc.from_zoom * (strip + dy) / strip;
                let scale = step(zoom / self.cfg.general.size.factor()).clamp(0.5, 2.5);
                if (scale - self.cfg.look.scale).abs() > 1e-3 {
                    self.cfg.look.scale = scale;
                    self.changed();
                }
            }
            (Grab::Island(i), true) => {
                // Sideways: the island takes the place the pointer is over.
                self.place_island(i, x);
            }
            (Grab::Island(i), false) => {
                // The island is centred on the strip, so its top moves by half of what its height does.
                let h0 = (bar::base_h(i, self.apps_rows) + 2.0 * theme::frame(&self.cfg)) * sc.from_value * z;
                let v = step(sc.from_value * (h0 + 2.0 * dy) / h0).clamp(0.5, 2.5);
                if (v - self.island_height(i)).abs() > 1e-3 {
                    if (v - 1.0).abs() < 1e-3 {
                        self.cfg.bar.heights.remove(i.key());
                    } else {
                        self.cfg.bar.heights.insert(i.key().to_string(), v);
                    }
                    self.cfg.bar.sizes.remove(i.key());
                    self.changed();
                }
            }
        }
        let need = (self.islands_height() * self.zoom()).ceil() as u32;
        if need > sc.max_h {
            sc.max_h = need;
            self.scaling = Some(sc);
            self.fit_layers();
        } else {
            self.scaling = Some(sc);
        }
    }

    /// Put island `i` where the pointer is, among the places the drag started from.
    fn place_island(&mut self, i: Island, x: f32) {
        let Some((held, slots)) = self.reorder.clone() else { return };
        if held != i || slots.is_empty() {
            return;
        }
        let others: Vec<Island> = slots.iter().filter(|(id, _)| *id != i).map(|(id, _)| *id).collect();
        let to = slots.iter().filter(|(id, cx)| *id != i && x >= *cx).count().min(others.len());
        let mut shown = others;
        shown.insert(to, i);
        if shown == self.islands_shown() {
            return;
        }
        // Islands that are not on the bar keep their place in the order; the rest follow the pointer.
        let on: std::collections::HashSet<Island> = shown.iter().copied().collect();
        let mut next = shown.into_iter();
        let mut order = vec![];
        for slot in &self.cfg.bar.order {
            if on.contains(slot) {
                if let Some(n) = next.next() {
                    order.push(n);
                }
            } else {
                order.push(*slot);
            }
        }
        order.extend(next);
        self.cfg.bar.order = order;
        self.changed();
    }

    /// Arrows where a drag would resize, the usual pointer elsewhere.
    fn update_cursor(&mut self) {
        let want = match self.scaling.filter(|s| s.moved) {
            Some(s) if s.sideways && matches!(s.target, Grab::Island(_)) => Cursor::Grabbing,
            Some(s) if s.sideways => Cursor::EwResize,
            Some(_) => Cursor::NsResize,
            None => match self.at {
                Some((oi, x, y)) if self.cfg.bar.style == BarStyle::Islands && self.outs.get(oi).is_some_and(|o| o.shape.gaps.iter().any(|g| g.contains(x, y))) => Cursor::EwResize,
                _ => Cursor::Default,
            },
        };
        if self.cursor_now != Some(want) {
            if let Some(d) = &self.cursor_dev {
                d.set_shape(self.enter_serial, want);
            }
            self.cursor_now = Some(want);
        }
    }
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

delegate_registry!(App);
impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}
smithay_client_toolkit::delegate_dispatch2!(App);

/// KWin's blur behind the islands.
struct Fx;
impl Dispatch2<ExtBackgroundEffectManagerV1, App> for Fx {
    fn event(&self, _: &mut App, _: &ExtBackgroundEffectManagerV1, _: ext_background_effect_manager_v1::Event, _: &Connection, _: &QueueHandle<App>) {}
}
impl Dispatch2<ExtBackgroundEffectSurfaceV1, App> for Fx {
    fn event(&self, _: &mut App, _: &ExtBackgroundEffectSurfaceV1, _: ext_background_effect_surface_v1::Event, _: &Connection, _: &QueueHandle<App>) {}
}

impl App {
    fn plugin_news(&mut self, n: plugs::Note) {
        use plugs::Note;
        match n {
            Note::Shown(id, s) => {
                self.plugs.shown.insert(id, s);
            }
            Note::Problem(id, Some(t)) => {
                self.plugs.problems.insert(id, t);
                self.retell();
            }
            Note::Problem(id, None) => {
                self.plugs.problems.remove(&id);
                self.retell();
            }
            Note::Set(id, key, v) => self.plugs.set(&id, &key, v),
            Note::Panel(id, n, first, p) => self.panel_news(id, n, first, p),
            Note::Picture(id, name, img) => self.panel_picture(&id, name, img),
            Note::Pins(on, off) => {
                self.pins.retain(|p| !off.contains(p));
                let new: Vec<String> = on.into_iter().filter(|p| !self.pins.contains(p)).collect();
                self.pins.extend(new);
                self.cfg.bar.pins = Some(self.pins.clone());
                let _ = self.cfg.save(&config_path());
                self.apply_cfg();
            }
            Note::Apps => {
                self.apps = desk::Apps::load();
                self.icons = desk::Icons::new();
            }
            Note::Launch(app) => {
                // One on the bar behaves as if its icon was clicked; any other is started.
                if self.view_tasks().iter().any(|t| t.id == app) {
                    self.act(Act::App(app), BTN_LEFT)
                } else {
                    self.apps.launch(&app)
                }
            }
            Note::Offers(o, wrong) => {
                self.plugs.offers = o;
                self.plugs.loading = false;
                self.plugs.word = wrong.first().cloned().unwrap_or_default();
                self.retell();
            }
            Note::Got(o, files) => {
                self.plugs.word.clear();
                let id = o.manifest.id.clone();
                let r = files.and_then(|f| bbb_plugins::market::install(&mut self.plugs.lib, &o, &f));
                match r {
                    Err(e) => self.plugs.word = e,
                    Ok(()) => self.plugs.sync(&id),
                }
                if self.menu.is_some() && self.plugs.word.is_empty() && !self.plugs.lib.runs(&id) {
                    // Next is what it may do, for the user to agree to.
                    let island = self.menu.as_ref().and_then(|m| m.island);
                    self.go(menu::Page::Allow(id), island);
                } else {
                    self.retell();
                }
            }
            Note::Logo(l) => {
                // Only one that can be drawn; the one before stays otherwise.
                if self.icons.logo(&l, 64, self.pal.text, self.pal.accent).is_some() {
                    self.run_menu(menu::Do::Logo(Some(l)));
                } else {
                    plugs::sorry(format!("{l} could not be read as a picture."));
                }
            }
            Note::Colour(part, c) => {
                if bbb_core::color::Color::parse(&c).is_some() {
                    let mut all = self.cfg.look.colours.clone();
                    *part.of_mut(&mut all) = c.trim().to_lowercase();
                    self.run_menu(menu::Do::Colours(all, true));
                }
            }
            Note::Make(id, name, what) => {
                if let Err(e) = self.plugs.make(&id, &name, &what) {
                    self.plugs.word = e;
                }
                self.retell();
            }
            Note::Changed => {
                if !self.plugs.changed().is_empty() {
                    self.retell();
                }
            }
        }
    }
}

fn config_path() -> std::path::PathBuf {
    desk::own_dir().join("config.toml")
}

fn motion_of(cfg: &Config) -> Motion {
    Motion {
        style: if cfg.look.style == bbb_core::config::MotionStyle::Calm { bbb_motion::Style::Calm } else { bbb_motion::Style::Springy },
        speed: match cfg.look.speed {
            bbb_core::config::MotionSpeed::Relaxed => bbb_motion::Speed::Relaxed,
            bbb_core::config::MotionSpeed::Snappy => bbb_motion::Speed::Snappy,
            _ => bbb_motion::Speed::Normal,
        },
        reduced: desk::ini(&desk::home().join(".config/kdeglobals"), "KDE", "AnimationDurationFactor").and_then(|v| v.parse::<f32>().ok()) == Some(0.0),
    }
}

/// `betterbottombar --scale 1.25` and the like: written to the config, which a running bar reads at once.
fn set_from_args(args: &[String]) -> bool {
    let mut cfg = Config::load(&config_path());
    let mut changed = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let v = match a.as_str() {
            "--scale" | "--style" | "--shape" | "--corners" | "--theme" | "--colour" | "--tile" | "--magnified" | "--gap" | "--size" | "--monitors" | "--edge-lights" | "--edge-speed" => {
                it.next().cloned().unwrap_or_default()
            }
            "--reset-sizes" => {
                cfg.look.scale = 1.0;
                cfg.bar.gap = 8.0;
                cfg.bar.sizes.clear();
                cfg.bar.heights.clear();
                cfg.bar.lengths.clear();
                changed = true;
                continue;
            }
            _ => continue,
        };
        match (a.as_str(), v.as_str()) {
            ("--scale", v) => cfg.look.scale = v.parse().unwrap_or(cfg.look.scale),
            ("--style", "dock") => cfg.bar.style = BarStyle::Dock,
            ("--style", "islands") => cfg.bar.style = BarStyle::Islands,
            ("--tile", v) => cfg.dock.tile = v.parse().unwrap_or(cfg.dock.tile),
            ("--magnified", v) => cfg.dock.magnified = v.parse().unwrap_or(cfg.dock.magnified),
            ("--monitors", "all") => {
                cfg.bar.screens.clear();
                cfg.bar.all_screens = true;
            }
            ("--monitors", v) if !v.is_empty() => cfg.bar.screens = v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
            ("--gap", v) => cfg.bar.gap = v.parse().unwrap_or(cfg.bar.gap),
            ("--edge-lights", v) => match Rgb::ALL.iter().copied().find(|m| m.key() == v) {
                Some(m) => cfg.look.edge_lights = m,
                None => {
                    eprintln!("betterbottombar: --edge-lights wants a pattern name, e.g. scanner, theater, fire, meteor (see --help)");
                    continue;
                }
            },
            ("--edge-speed", v) => cfg.look.edge_speed = v.parse().unwrap_or(cfg.look.edge_speed),
            ("--theme", "plasma") => cfg.look.theme = Theme::Auto,
            ("--theme", "dark") => cfg.look.theme = Theme::Dark,
            ("--theme", "light") => cfg.look.theme = Theme::Light,
            ("--theme", "custom") => cfg.look.theme = Theme::Custom,
            ("--theme", v) if theme::ready().iter().any(|(n, _)| theme::key(n) == theme::key(v)) => {
                cfg.look.theme = Theme::Custom;
                cfg.look.colours = theme::ready().into_iter().find(|(n, _)| theme::key(n) == theme::key(v)).unwrap().1;
            }
            ("--colour", v) => {
                let found = v.split_once('=').and_then(|(n, c)| Some((theme::Part::ALL.into_iter().find(|p| p.key() == n)?, bbb_core::color::Color::parse(c)?)));
                let Some((part, c)) = found else {
                    eprintln!("betterbottombar: --colour wants part=#rrggbb, e.g. bubble=#1e1e2e (parts: bubble text accent edge)");
                    continue;
                };
                cfg.look.theme = Theme::Custom;
                *part.of_mut(&mut cfg.look.colours) = c.hex();
                cfg.look.mine = cfg.look.colours.clone();
            }
            ("--corners", v) => cfg.bar.corner = v.parse().unwrap_or(cfg.bar.corner),
            ("--shape", v) => {
                let (name, form) = v.split_once('=').map_or((None, v), |(n, f)| (Some(n), f));
                let form = Form::ALL.iter().copied().find(|f| format!("{f:?}").eq_ignore_ascii_case(form)).ok_or(form);
                match (name, form) {
                    (None, Ok(f)) => {
                        cfg.bar.shape = f;
                        cfg.bar.shapes.clear();
                    }
                    (Some(n), Ok(f)) if Island::from_key(n).is_some() => {
                        cfg.bar.shapes.insert(n.into(), f);
                    }
                    (Some(n), Err("same")) => {
                        cfg.bar.shapes.remove(n);
                    }
                    _ => {
                        eprintln!("betterbottombar: --shape wants a shape or island=shape, e.g. hexagon or cpu=leaf (pill rounded square cut hexagon slanted leaf ticket tab; islands: status pill apps memory cpu disk network)");
                        continue;
                    }
                }
            }
            ("--size", v) if v.contains('=') => {
                let (name, n) = v.split_once('=').unwrap();
                match (Island::ALL.iter().find(|i| i.key() == name), n.parse::<f32>()) {
                    (Some(_), Ok(n)) => {
                        cfg.bar.sizes.remove(name);
                        cfg.bar.heights.insert(name.to_string(), n);
                        cfg.bar.lengths.insert(name.to_string(), n);
                    }
                    _ => {
                        eprintln!("betterbottombar: --size wants island=number, e.g. cpu=1.2 (islands: status pill apps memory cpu disk network)");
                        continue;
                    }
                }
            }
            (k, v) => {
                eprintln!("betterbottombar: {k} does not take {v:?}");
                continue;
            }
        }
        changed = true;
    }
    if changed {
        cfg.repair();
        let _ = std::fs::create_dir_all(desk::own_dir());
        match cfg.save(&config_path()) {
            Ok(()) => println!(
                "style {:?}, scale {}, gap {}, island heights {:?}, lengths {:?}, shape {:?} {:?}, theme {:?}",
                cfg.bar.style, cfg.look.scale, cfg.bar.gap, cfg.bar.heights, cfg.bar.lengths, cfg.bar.shape, cfg.bar.shapes, cfg.look.theme
            ),
            Err(e) => eprintln!("betterbottombar: could not write {}: {e}", config_path().display()),
        }
    }
    changed
}

/// The dock settings cupertino-dock had, the first time the dock is set up here.
fn import_dock(cfg: &mut Config) {
    let rc = desk::home().join(".config/cupertino-dockrc");
    if let Some(t) = desk::ini(&rc, "General", "tileSize").and_then(|v| v.parse().ok()) {
        cfg.dock.tile = t;
    }
    if let Some(t) = desk::ini(&rc, "General", "magnifiedSize").and_then(|v| v.parse().ok()) {
        cfg.dock.magnified = t;
    }
    if let Some(f) = desk::ini(&rc, "General", "folders") {
        cfg.dock.folders = f.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    }
    cfg.repair();
}

/// Wakes the loop when the config folder changes; editors replace files, so the folder is watched.
fn watch_config() -> Option<std::os::fd::OwnedFd> {
    use std::os::fd::FromRawFd;
    let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
    if fd < 0 {
        return None;
    }
    let dir = std::ffi::CString::new(desk::own_dir().to_string_lossy().as_bytes()).ok()?;
    if unsafe { libc::inotify_add_watch(fd, dir.as_ptr(), libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO) } < 0 {
        unsafe { libc::close(fd) };
        return None;
    }
    Some(unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) })
}

fn pid_file() -> std::path::PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir).join("betterbottombar.pid")
}

/// A program's file. Once a newer copy has been installed over it, the system adds "(deleted)" to the
/// old one's path; the new copy is at the path without that.
fn program(pid: &str) -> Option<std::path::PathBuf> {
    let p = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    Some(p.to_str().and_then(|s| s.strip_suffix(" (deleted)")).map(Into::into).unwrap_or(p))
}

fn running() -> Option<i32> {
    let pid: i32 = std::fs::read_to_string(pid_file()).ok()?.trim().parse().ok()?;
    let exe = program(&pid.to_string())?;
    let me = program("self")?;
    (exe.file_name() == me.file_name() && pid != std::process::id() as i32).then_some(pid)
}

/// Into `~/.local/bin`, started with every Plasma session; or out again.
fn install(on: bool) {
    let bin = desk::home().join(".local/bin/betterbottombar");
    let auto = desk::home().join(".config/autostart/betterbottombar.desktop");
    // In the app menu too, to bring the bar back after it was quit.
    let entry_path = desk::home().join(".local/share/applications/betterbottombar.desktop");
    if !on {
        if let Some(pid) = running() {
            unsafe { libc::kill(pid, libc::SIGTERM) };
        }
        let _ = std::fs::remove_file(&auto);
        let _ = std::fs::remove_file(&entry_path);
        let _ = std::fs::remove_file(&bin);
        println!("removed {} and {}; settings stay in {}", bin.display(), auto.display(), desk::own_dir().display());
        return;
    }
    let me = std::env::current_exe().expect("own path");
    let _ = std::fs::create_dir_all(bin.parent().unwrap());
    let _ = std::fs::create_dir_all(auto.parent().unwrap());
    if me != bin {
        // A running copy keeps its file open; write beside it and swap.
        let tmp = bin.with_extension("new");
        if let Err(e) = std::fs::copy(&me, &tmp).and_then(|_| std::fs::rename(&tmp, &bin)) {
            eprintln!("could not copy to {}: {e}", bin.display());
            return;
        }
    }
    // KWin lets a program see the open windows and take their pictures only if its entry says so.
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=BetterBottomBar\nComment=A bar of glass islands with plugins\nExec={}\nIcon=view-app-grid-symbolic\nX-KDE-autostart-phase=2\nX-KDE-Wayland-Interfaces=org_kde_plasma_window_management\nX-KDE-DBUS-Restricted-Interfaces=org.kde.KWin.ScreenShot2\nCategories=Utility;\n",
        bin.display()
    );
    let _ = std::fs::create_dir_all(entry_path.parent().unwrap());
    if let Err(e) = std::fs::write(&entry_path, &entry) {
        eprintln!("could not write {}: {e}", entry_path.display());
    }
    if let Err(e) = std::fs::write(&auto, entry) {
        eprintln!("could not write {}: {e}", auto.display());
        return;
    }
    println!("installed to {}; it starts with Plasma from now on ({})", bin.display(), auto.display());
}

/// The user's first name, as the system knows it.
fn user_name() -> String {
    let pw = unsafe { libc::getpwuid(libc::getuid()) };
    if pw.is_null() {
        return String::new();
    }
    let gecos = unsafe { std::ffi::CStr::from_ptr((*pw).pw_gecos) }.to_string_lossy().to_string();
    let full = gecos.split(',').next().unwrap_or("").trim().to_string();
    let n = if full.is_empty() { unsafe { std::ffi::CStr::from_ptr((*pw).pw_name) }.to_string_lossy().to_string() } else { full };
    let first = n.split(' ').next().unwrap_or("").to_string();
    let mut c = first.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// Pins: those in the config, else the ones the dock that was here before kept.
fn pins(cfg: &Config, apps: &desk::Apps) -> Vec<String> {
    if let Some(p) = &cfg.bar.pins {
        return p.clone();
    }
    let dock = desk::ini(&desk::home().join(".config/cupertino-dockrc"), "General", "pinned").unwrap_or_default();
    let mut v: Vec<String> = dock.split(',').map(|s| s.trim().trim_end_matches(".desktop").to_string()).filter(|s| s == "launchpad" || apps.all.contains_key(s)).collect();
    if v.is_empty() {
        v = ["org.kde.dolphin", "firefox", "org.kde.konsole", "systemsettings"].iter().map(|s| s.to_string()).filter(|s| apps.all.contains_key(s)).collect();
    }
    v
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |a: &str| args.iter().any(|x| x == a);
    if has("--help") || has("-h") {
        println!("{}", cli::HELP);
        return;
    }
    if args.first().is_some_and(|a| a == "plugin") {
        std::process::exit(cli::plugin(&args[1..]));
    }
    if let [a, uuid] = args.as_slice() {
        // Whether KWin hands pictures to this program, as it is installed.
        if a == "--picture" {
            match preview::capture(uuid, (184, 104)) {
                Ok(p) => println!("{} x {}", p.width(), p.height()),
                Err(e) => println!("no: {e}"),
            }
            return;
        }
    }
    if !has("--uninstall") {}
    if has("--install") || has("--uninstall") {
        return install(has("--install"));
    }
    if set_from_args(&args) {
        return;
    }
    if let Some(pid) = running() {
        if has("--quit") {
            unsafe { libc::kill(pid, libc::SIGTERM) };
        } else {
            eprintln!("betterbottombar is already running (pid {pid}); `betterbottombar --quit` ends it");
        }
        return;
    }
    if has("--quit") {
        return;
    }
    let _ = std::fs::write(pid_file(), std::process::id().to_string());
    // Signals go to one thread that waits for them; every thread started after this inherits the mask.
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGTERM);
        libc::sigaddset(&mut set, libc::SIGINT);
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
    }

    let cfg_path = config_path();
    let mut cfg = Config::load(&cfg_path);
    cfg.repair();
    let text = std::fs::read_to_string(&cfg_path).unwrap_or_default();
    if !text.contains("[dock]") {
        import_dock(&mut cfg);
        let _ = std::fs::create_dir_all(desk::own_dir());
        let _ = cfg.save(&cfg_path);
    }

    let conn = Connection::connect_to_env().expect("BetterBottomBar needs a Wayland session (KDE Plasma 6)");
    let (globals, queue) = registry_queue_init::<App>(&conn).expect("Wayland registry");
    let qh = queue.handle();
    let mut event_loop: EventLoop<App> = EventLoop::try_new().expect("event loop");
    WaylandSource::new(conn.clone(), queue).insert(event_loop.handle()).expect("Wayland source");

    let compositor = CompositorState::bind(&globals, &qh).expect("wl_compositor");
    let layers = LayerShell::bind(&globals, &qh).expect("the compositor has no layer shell; BetterBottomBar needs KWin or another wlroots-style compositor");
    let shm = Shm::bind(&globals, &qh).expect("wl_shm");
    let effects = globals.bind::<ExtBackgroundEffectManagerV1, _, _>(&qh, 1..=1, Fx).ok();
    if effects.is_none() {
        eprintln!("betterbottombar: no ext-background-effect, the glass will not be blurred");
    }
    let wm = if cfg.bar.watch_windows {
        globals.bind::<wayland_protocols_plasma::plasma_window_management::client::org_kde_plasma_window_management::OrgKdePlasmaWindowManagement, _, _>(&qh, 1..=16, tasks::Manager).ok()
    } else {
        None
    };
    if cfg.bar.watch_windows && wm.is_none() {
        eprintln!("betterbottombar: no Plasma window management, the bar will show pinned apps only");
    }
    let cursor = CursorShapeManager::bind(&globals, &qh).ok();

    let (media_tx, media_rx) = std::sync::mpsc::channel();
    let apps = desk::Apps::load();
    let pal = desk::palette(&cfg);
    let motion = motion_of(&cfg);
    // Load, music and plugins arrive on a channel that wakes the loop.
    let (tx, rx) = calloop::channel::channel::<sources::Msg>();
    let plugs = plugs::Plugs::new(tx.clone(), &apps);
    let mut app = App {
        registry: RegistryState::new(&globals),
        seats: SeatState::new(&globals, &qh),
        outputs: OutputState::new(&globals, &qh),
        compositor,
        layers,
        shm,
        effects,
        cursor,
        cursor_dev: None,
        pointer: None,
        outs: vec![],
        try_mode: has("--try"),
        fonts: paint::Fonts::new(&cfg.look.font),
        cache: Default::default(),
        icons: desk::Icons::new(),
        pins: pins(&cfg, &apps),
        apps,
        cfg,
        pal,
        motion,
        lit: Instant::now(),
        name: user_name(),
        windows: tasks::Windows { manager: wm, ..Default::default() },
        stats: Default::default(),
        sound: None,
        cpu: vec![],
        track: None,
        media: media_tx,
        widths: HashMap::new(),
        apps_rows: 1,
        anims: HashMap::new(),
        hover: None,
        pressed: None,
        at: None,
        starting: HashMap::new(),
        resizing: None,
        scaling: None,
        reorder: None,
        heats: HashMap::new(),
        burnt: 0,
        enter_serial: 0,
        cursor_now: None,
        dock_pointer: 0.0,
        xdg: smithay_client_toolkit::shell::xdg::XdgShell::bind(&globals, &qh).ok(),
        seat: None,
        menu: None,
        last_menu_at: None,
        qh: Some(qh.clone()),
        screens_changed: true,
        shift: false,
        alt: false,
        keyboard: None,
        preview: None,
        panel: None,
        panel_asked: None,
        panel_shut: None,
        pictures: HashMap::new(),
        plugs,
        tx: tx.clone(),
        turned: (String::new(), 0.0),
        press_serial: 0,
        restart: false,
        exit: false,
    };

    plugs::watch(tx.clone());
    plugs::watch_apps(tx.clone());
    sources::stats(tx.clone());
    sources::sound(tx.clone());
    sources::media(tx, media_rx);
    event_loop
        .handle()
        .insert_source(rx, |e, _, app: &mut App| {
            let calloop::channel::Event::Msg(m) = e else { return };
            match m {
                sources::Msg::Stats(s) => {
                    app.cpu.push(s.cpu);
                    if app.cpu.len() > 30 {
                        app.cpu.remove(0);
                    }
                    app.stats = s;
                }
                sources::Msg::Track(t) => app.track = t,
                sources::Msg::Sound(s) => app.sound = Some(s),
                sources::Msg::Plugin(n) => app.plugin_news(n),
                sources::Msg::Picture(w, p) => {
                    app.pictures.insert(w, p);
                    if let Some(p) = &mut app.preview {
                        p.dirty = true;
                    }
                    return;
                }
            }
            app.changed();
        })
        .expect("channel");
    if let Some(fd) = watch_config() {
        let src = calloop::generic::Generic::new(fd, calloop::Interest::READ, calloop::Mode::Level);
        event_loop
            .handle()
            .insert_source(src, |_, fd, app: &mut App| {
                use std::os::fd::AsRawFd;
                let mut buf = [0u8; 4096];
                let mut ours = false;
                loop {
                    let n = unsafe { libc::read(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
                    if n <= 0 {
                        break;
                    }
                    let mut i = 0usize;
                    while i + 16 <= n as usize {
                        let len = u32::from_ne_bytes(buf[i + 12..i + 16].try_into().unwrap()) as usize;
                        let name = &buf[i + 16..(i + 16 + len).min(n as usize)];
                        ours |= name.starts_with(b"config.toml\0") || name == b"config.toml";
                        i += 16 + len;
                    }
                }
                if ours {
                    app.reload();
                }
                Ok(calloop::PostAction::Continue)
            })
            .expect("config watch");
    }
    // The clock turns over on the minute.
    let next_minute = || Duration::from_millis(60_000 - (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() % 60_000) as u64 + 30);
    event_loop
        .handle()
        .insert_source(calloop::timer::Timer::from_duration(next_minute()), move |_, _, app: &mut App| {
            app.changed();
            calloop::timer::TimeoutAction::ToDuration(next_minute())
        })
        .expect("timer");
    // Ending on a signal still removes the pid file.
    let (sig_tx, sig_rx) = calloop::channel::channel::<()>();
    std::thread::spawn(move || {
        let mut set: libc::sigset_t = unsafe { std::mem::zeroed() };
        unsafe {
            libc::sigemptyset(&mut set);
            libc::sigaddset(&mut set, libc::SIGTERM);
            libc::sigaddset(&mut set, libc::SIGINT);
            let mut sig = 0;
            libc::sigwait(&set, &mut sig);
        }
        let _ = sig_tx.send(());
    });
    event_loop.handle().insert_source(sig_rx, |_, _, app: &mut App| app.exit = true).expect("signals");

    while !app.exit {
        // While something moves, wake for its next frame; otherwise sleep until something happens.
        let wait = if app.moving(Instant::now()) || app.panel_moving(Instant::now()) {
            Some(Duration::from_millis(4))
        } else {
            [app.preview_due(), app.lights_due(Instant::now()), app.menu_due(Instant::now())].into_iter().flatten().min()
        };
        if app.restart {
            app.exit = true;
        }
        if event_loop.dispatch(wait, &mut app).is_err() {
            break;
        }
        app.flush(&qh);
        let _ = conn.flush();
    }
    let _ = std::fs::remove_file(pid_file());
    if app.restart {
        // The same process, started afresh: it keeps its place in its systemd unit.
        use std::os::unix::process::CommandExt;
        if let Some(me) = program("self") {
            let err = std::process::Command::new(me).args(std::env::args().skip(1)).exec();
            eprintln!("betterbottombar: could not restart: {err}");
        }
    }
}
