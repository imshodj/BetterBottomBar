//! Opening menus, filling them, and doing what was chosen.

use crate::bar::Act;
use crate::menu::{self, check, go, notes, row, step, wrap, Do, Item, Menu, Page};
use crate::plugs;
use crate::theme::{self, Part};
use crate::{config_path, desk, motion_of, pins, sources, App, BarStyle};
use bbb_core::config::{Colours, Form, Island, Rgb, Theme, Trim};
use smithay_client_toolkit::shell::xdg::popup::{Popup, PopupConfigure, PopupHandler};
use smithay_client_toolkit::shell::xdg::window::{Window, WindowConfigure, WindowHandler};
use smithay_client_toolkit::shell::xdg::XdgPositioner;
use smithay_client_toolkit::shm::slot::SlotPool;
use std::time::Instant;
use tiny_skia::Pixmap;
use wayland_client::protocol::wl_shm;
use wayland_client::{Connection, QueueHandle};
use wayland_protocols::xdg::shell::client::xdg_positioner::{Anchor, ConstraintAdjustment, Gravity};

fn island_name(i: Island) -> &'static str {
    match i {
        Island::Status => "Clock and volume",
        Island::Pill => "Pill",
        Island::Apps => "Apps",
        Island::Memory => "Memory",
        Island::Cpu => "Processor",
        Island::Disk => "Disk",
        Island::Network => "Network",
        Island::Plugin(_) => "Plugin",
    }
}

fn short(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        s.chars().take(n - 1).collect::<String>() + "…"
    }
}

/// Text cut with an ellipsis where it would leave its room.
pub fn fitted(fonts: &mut crate::paint::Fonts, s: &str, size: f32, weight: u16, w: f32) -> String {
    // The painter clips too; this only makes the cut look meant. Letters are about half as wide as high.
    let most = (w / (size * 0.38)) as usize;
    let mut t: String = s.chars().take(most).collect();
    let mut cut = t.len() < s.len();
    while fonts.measure(&if cut { format!("{t}…") } else { t.clone() }, size, weight).0 > w && t.pop().is_some() {
        cut = true;
    }
    if cut {
        format!("{}…", t.trim_end())
    } else {
        t
    }
}

impl App {
    /// An island's name, a plugin's by its own.
    fn called(&self, i: Island) -> String {
        i.plugin_id().map_or_else(|| island_name(i).to_string(), |id| self.plugs.lib.name(id))
    }

    /// What a right click at this spot offers.
    pub fn menu_for(&self, act: Option<&Act>, island: Option<Island>) -> (Page, Vec<Item>) {
        let mut v = vec![];
        match act {
            Some(Act::Plugin { id, part }) => {
                let lib = &self.plugs.lib;
                let p = self.plugs.part(id, part);
                v.push(Item::Head(short(&p.filter(|p| !p.title.is_empty()).map_or_else(|| lib.name(id), |p| p.title.clone()), 44)));
                if let Some(t) = self.plugs.problems.get(id) {
                    notes(&mut v, t, true);
                    if lib.wants_more(id) {
                        v.push(go("See what it wants…", Page::Allow(id.clone())));
                    }
                    v.push(Item::Line);
                }
                let mut lines = |list: &[bbb_plugins::Entry]| {
                    for e in list {
                        v.push(match e.clicks {
                            true => Item::Row { label: e.label.clone(), check: e.checked, act: Do::PluginMenu(id.clone(), e.id.clone()), keep: false },
                            false => Item::Note(e.label.clone(), false),
                        });
                    }
                    if !list.is_empty() {
                        v.push(Item::Line);
                    }
                };
                lines(p.map(|p| p.menu.as_slice()).unwrap_or_default());
                lines(self.plugs.shown.get(id).map(|s| s.menu.as_slice()).unwrap_or_default());
                v.push(go(format!("{} settings…", lib.name(id)), Page::Plugin(id.clone())));
                v.push(row("Bar settings…", Do::Settings(island)));
                return (Page::Other, v);
            }
            Some(Act::App(id)) => {
                let tasks = self.view_tasks();
                let t = tasks.iter().find(|t| &t.id == id);
                let app = self.apps.all.get(id);
                let name = app.map(|a| a.name.clone()).or_else(|| t.map(|t| t.name.clone())).unwrap_or_else(|| id.clone());
                v.push(Item::Head(name));
                let windows = t.map(|t| t.windows.clone()).unwrap_or_default();
                for uuid in &windows {
                    if let Some(w) = self.windows.all.get(uuid) {
                        let title = if w.title.is_empty() { "Window".to_string() } else { short(&w.title, 48) };
                        v.push(Item::Row { label: title, check: Some(w.state & crate::tasks::ACTIVE != 0), act: Do::Activate(uuid.clone()), keep: false });
                    }
                }
                if !windows.is_empty() {
                    v.push(Item::Line);
                }
                v.push(row(if windows.is_empty() { "Open" } else { "New window" }, if windows.is_empty() { Do::Launch(id.clone()) } else { Do::NewWindow(id.clone()) }));
                if let Some(a) = app {
                    for (n, e) in a.actions.iter().filter(|(n, _)| !n.to_lowercase().contains("new window")).take(6) {
                        v.push(row(n.clone(), Do::Exec(e.clone())));
                    }
                }
                v.push(Item::Line);
                if self.pins.contains(id) {
                    v.push(row("Unpin from bar", Do::Unpin(id.clone())));
                } else if app.is_some() {
                    v.push(row("Pin to bar", Do::Pin(id.clone())));
                }
                let pids = if self.alt { self.windows.processes(&windows) } else { vec![] };
                match windows.len() {
                    0 => {}
                    _ if !pids.is_empty() => {
                        v.push(row("Force quit", Do::Kill(id.clone())));
                        // Web apps live in the browser's process, for one.
                        let mut with: Vec<String> = tasks.iter().filter(|t| &t.id != id && self.windows.processes(&t.windows).iter().any(|p| pids.contains(p))).map(|t| t.name.clone()).collect();
                        with.dedup();
                        if !with.is_empty() {
                            notes(&mut v, &format!("This also ends {}.", with.join(", ")), true);
                        }
                    }
                    1 => v.push(row("Close", Do::Close(windows[0].clone()))),
                    n => v.push(row(format!("Close all {n} windows"), Do::CloseAll(id.clone()))),
                }
                v.push(Item::Line);
                v.push(row("Bar settings…", Do::Settings(island)));
                return (Page::App(id.clone()), v);
            }
            Some(Act::Start) => {
                v.push(Item::Head("Power".into()));
                v.push(row("Lock screen", Do::Lock));
                v.push(row("Sleep", Do::Sleep));
                v.push(row("Log out…", Do::LogOut));
                v.push(row("Restart…", Do::Reboot));
                v.push(row("Shut down…", Do::PowerOff));
                v.push(Item::Line);
                v.push(row("System Settings", Do::SystemSettings));
                v.push(go("Change logo…", Page::Logo));
            }
            Some(Act::PlayPause) if self.track.is_some() => {
                let t = self.track.as_ref().unwrap();
                v.push(Item::Head(short(&t.title, 40)));
                v.push(row(if t.playing { "Pause" } else { "Play" }, Do::PlayPause));
                v.push(row("Next", Do::Next));
                v.push(row("Previous", Do::Previous));
            }
            _ => return (Page::Settings, self.settings_items(island)),
        }
        v.push(Item::Line);
        v.push(row("Bar settings…", Do::Settings(island)));
        (Page::Other, v)
    }

    /// The lines of a page as things are now.
    pub fn page_items(&self, page: &Page, island: Option<Island>) -> Vec<Item> {
        let lib = &self.plugs.lib;
        let plug = |p: Page| go("Back", p);
        let mut v = vec![];
        match page {
            Page::Other => {}
            Page::Logo => {
                v.push(Item::Head("Logo".into()));
                let now = self.cfg.bar.icons.get("start");
                v.push(check("Bubbles", now.is_none(), Do::Logo(None)));
                let mut known = vec![];
                known.extend(desk::distribution());
                known.push(("KDE Plasma".into(), "start-here-kde-plasma".into()));
                known.retain(|(_, i)| self.icons.exists(i));
                for (name, icon) in &known {
                    v.push(check(name, now == Some(icon), Do::Logo(Some(icon.clone()))));
                }
                if let Some(n) = now.filter(|n| !known.iter().any(|k| &k.1 == *n)) {
                    let name = std::path::Path::new(n).file_name().map_or(n.clone(), |f| f.to_string_lossy().into_owned());
                    v.push(check(short(&name, 30), true, Do::Logo(Some(n.clone()))));
                }
                v.push(Item::Line);
                v.push(row("Another icon…", Do::LogoIcon));
                v.push(row("A picture of mine…", Do::LogoFile));
                v.push(Item::Line);
                v.push(row("Bar settings…", Do::Settings(island)));
            }
            Page::Theme => {
                let l = &self.cfg.look;
                let set = |c: &Colours| Part::ALL.iter().filter_map(|p| bbb_core::color::Color::parse(p.of(c))).collect::<Vec<_>>();
                v.push(Item::Head("Start from".into()));
                v.push(Item::Dots { label: "Plasma's colours".into(), of: vec![], value: String::new(), on: l.colours == Colours::default(), act: Do::Colours(Colours::default(), false), keep: true });
                if l.mine != Colours::default() {
                    v.push(Item::Dots { label: "My colours".into(), of: set(&l.mine), value: String::new(), on: l.colours == l.mine, act: Do::Colours(l.mine.clone(), false), keep: true });
                }
                for (name, c) in theme::ready() {
                    v.push(Item::Dots { label: name.into(), of: set(&c), value: String::new(), on: l.colours == c, act: Do::Colours(c, false), keep: true });
                }
                v.push(Item::Head("Change a colour".into()));
                for p in Part::ALL {
                    let c = p.now(&l.colours, &self.pal);
                    let value = if p.of(&l.colours).is_empty() { "automatic".into() } else { c.hex() };
                    v.push(Item::Dots { label: format!("{}…", p.name()), of: vec![c], value, on: false, act: Do::Colour(p), keep: false });
                }
                let frame = |n: &str, t| (n.to_string(), l.colours.trim == t, Do::Colours(Colours { trim: t, ..l.colours.clone() }, true));
                v.push(Item::Choice { label: "Frame".into(), of: vec![frame("Thin line", Trim::Thin), frame("Moulding", Trim::Moulding)] });
                v.push(step("Glass", format!("{}%", (l.tint * 100.0).round()), Do::Tint(-0.05), Do::Tint(0.05)));
                v.push(Item::Line);
                v.push(row("Bar settings…", Do::Settings(island)));
            }
            Page::Lights => {
                let l = &self.cfg.look;
                v.push(Item::Head("Edge lights".into()));
                for m in Rgb::ALL.iter().copied() {
                    v.push(check(m.name(), l.edge_lights == m, Do::EdgeLights(m)));
                }
                v.push(Item::Line);
                // Always there, so the rows stay under the pointer; a dash while there are no lights.
                let value = if l.edge_lights == Rgb::Off { "–".into() } else { format!("{}%", (l.edge_speed * 100.0).round()) };
                v.push(step("Speed", value, Do::EdgeSpeed(-0.25), Do::EdgeSpeed(0.25)));
                v.push(Item::Line);
                v.push(row("Bar settings…", Do::Settings(island)));
            }
            Page::Shape(own) => {
                let b = &self.cfg.bar;
                let one = island.filter(|_| *own);
                v.push(Item::Head(match one {
                    Some(i) => format!("Shape of {}", short(&self.called(i), 24)),
                    None => "Shape of the bubbles".into(),
                }));
                if let Some(i) = island {
                    let name = format!("Only {}", short(&self.called(i), 14));
                    v.push(Item::Choice { label: "Change".into(), of: vec![("All".into(), !own, Do::Go(Page::Shape(false))), (name, *own, Do::Go(Page::Shape(true)))] });
                }
                let its = one.and_then(|i| b.shapes.get(i.key()).copied());
                if one.is_some() {
                    v.push(Item::Form { label: "Same as the others".into(), form: b.shape, corner: b.corner, on: its.is_none(), act: Do::Shape(one, None) });
                }
                for (name, form) in [
                    ("Pill", Form::Pill),
                    ("Rounded", Form::Rounded),
                    ("Square", Form::Square),
                    ("Cut corners", Form::Cut),
                    ("Hexagon", Form::Hexagon),
                    ("Slanted", Form::Slanted),
                    ("Leaf", Form::Leaf),
                    ("Ticket", Form::Ticket),
                    ("Tab", Form::Tab),
                ] {
                    let on = if one.is_some() { its == Some(form) } else { b.shape == form };
                    v.push(Item::Form { label: name.into(), form, corner: b.corner, on, act: Do::Shape(one, Some(form)) });
                }
                // Always there, so the rows stay under the pointer; a dash while no shape in use has such corners.
                let used = crate::outline::has_corner(b.shape) || b.shapes.values().any(|f| crate::outline::has_corner(*f));
                let value = if used { format!("{}%", (b.corner * 100.0).round()) } else { "–".into() };
                v.push(step("Corners", value, Do::Corner(-0.1), Do::Corner(0.1)));
                v.push(Item::Line);
                v.push(row("Bar settings…", Do::Settings(island)));
            }
            Page::App(id) => return self.menu_for(Some(&Act::App(id.clone())), island).1,
            Page::Settings => return self.settings_items(island),
            Page::Monitors => return self.monitor_items(island),
            Page::Plugins => {
                v.push(Item::Head("Plugins".into()));
                for (id, m) in &lib.found {
                    let label = match (m, self.plugs.problems.contains_key(id)) {
                        (Err(_), _) | (_, true) => format!("{}  (needs a look)", lib.name(id)),
                        _ => lib.name(id),
                    };
                    v.push(Item::Row { label, check: Some(lib.state(id).on), act: Do::Go(Page::Plugin(id.clone())), keep: true });
                }
                if lib.found.is_empty() {
                    v.push(Item::Note("None yet. The marketplace has some to start with.".into(), false));
                }
                if self.cfg.bar.style == BarStyle::Dock {
                    notes(&mut v, "Plugins show in the islands style only.", true);
                }
                v.push(Item::Line);
                v.push(go("Marketplace…", Page::Market(0)));
                v.push(row("Make one with AI…", Do::PluginMake));
                v.push(Item::Line);
                v.push(plug(Page::Settings));
            }
            Page::Plugin(id) => {
                v.push(Item::Head(lib.name(id)));
                let state = lib.state(id);
                if let Some(p) = self.plugs.problems.get(id) {
                    notes(&mut v, p, true);
                } else if let Some(m) = lib.manifest(id) {
                    notes(&mut v, &m.description, false);
                }
                v.push(Item::Line);
                if let Some(m) = lib.manifest(id) {
                    v.push(check("On the bar", lib.runs(id), if lib.runs(id) { Do::PluginOff(id.clone()) } else { Do::Go(Page::Allow(id.clone())) }));
                    if lib.runs(id) {
                        let at = self.cfg.bar.inside.get(id).and_then(|k| Island::from_key(k));
                        v.push(go(format!("Place: {}…", at.map_or("a bubble of its own".into(), |i| format!("inside {}", self.called(i)))), Page::Place(id.clone())));
                    }
                    let set = lib.settings(id);
                    for s in m.settings.iter().take(10) {
                        let now = &set[&s.key];
                        let ask = Do::PluginAsk(id.clone(), s.key.clone());
                        v.push(match s.kind {
                            bbb_plugins::Kind::Switch => check(&s.label, now == true, Do::PluginSet(id.clone(), s.key.clone(), serde_json::json!(now != true))),
                            bbb_plugins::Kind::Choice if s.options.len() <= 3 => {
                                Item::Choice { label: s.label.clone(), of: s.options.iter().map(|o| (o.clone(), now == o, Do::PluginSet(id.clone(), s.key.clone(), serde_json::json!(o)))).collect() }
                            }
                            // Too many to stand side by side: each click takes the next.
                            bbb_plugins::Kind::Choice => {
                                let at = s.options.iter().position(|o| now == o).unwrap_or(0);
                                Item::Row {
                                    label: format!("{}: {}", s.label, s.options[at]),
                                    check: None,
                                    act: Do::PluginSet(id.clone(), s.key.clone(), serde_json::json!(s.options[(at + 1) % s.options.len()])),
                                    keep: true,
                                }
                            }
                            bbb_plugins::Kind::Secret => row(format!("{}: {}", s.label, if now == "" { "not set…" } else { "set, change…" }), ask),
                            _ => {
                                let t = now.as_str().map(str::to_string).unwrap_or_else(|| now.to_string());
                                row(format!("{}: {}", s.label, if t.is_empty() { "not set…".into() } else { short(&t, 30) }), ask)
                            }
                        });
                    }
                    v.push(Item::Line);
                    if self.plugs.offers.iter().any(|o| &o.manifest.id == id && o.from == state.from && bbb_plugins::market::newer(&o.manifest.version, &m.version)) {
                        v.push(Item::Row { label: "Update".into(), check: None, act: Do::PluginGet(id.clone()), keep: true });
                    }
                }
                if state.from == bbb_plugins::library::YOURS {
                    v.push(row("Open its folder", Do::PluginFolder(id.clone())));
                }
                v.push(go("Remove…", Page::Remove(id.clone())));
                v.push(plug(Page::Plugins));
            }
            Page::Allow(id) => {
                let Some(m) = lib.manifest(id) else { return self.page_items(&Page::Plugins, island) };
                v.push(Item::Head(format!("Turn on {}?", m.name)));
                let words = m.permissions.words(&m.settings);
                if words.is_empty() {
                    notes(&mut v, "It only draws on the bar. It cannot reach the internet, your files or other programs.", false);
                } else {
                    v.push(Item::Note("It will be able to:".into(), false));
                    for (w, warn) in words {
                        let mut l = vec![];
                        notes(&mut l, &format!("•  {w}"), warn);
                        v.extend(l);
                    }
                }
                if m.permissions.run.iter().any(|r| r == "*") {
                    notes(&mut v, "Only turn this on if you trust who made it.", true);
                }
                v.push(Item::Line);
                v.push(row("Allow and turn on", Do::PluginAllow(id.clone())));
                v.push(go("Not now", Page::Plugin(id.clone())));
            }
            Page::Place(id) => {
                v.push(Item::Head(format!("Where should {} be?", lib.name(id))));
                let at = self.cfg.bar.inside.get(id).and_then(|k| Island::from_key(k));
                v.push(check("In a bubble of its own", at.is_none(), Do::PluginInside(id.clone(), None)));
                for i in self.islands_shown() {
                    if i.plugin_id() != Some(id) {
                        v.push(check(format!("Inside {}", self.called(i)), at == Some(i), Do::PluginInside(id.clone(), Some(i))));
                    }
                }
                v.push(Item::Line);
                v.push(plug(Page::Plugin(id.clone())));
            }
            Page::Remove(id) => {
                v.push(Item::Head(format!("Remove {}?", lib.name(id))));
                notes(
                    &mut v,
                    if lib.state(id).from == bbb_plugins::library::YOURS { "Its files are put aside, not deleted. Its settings are forgotten." } else { "Its settings are forgotten too." },
                    false,
                );
                v.push(Item::Line);
                v.push(go("Keep it", Page::Plugin(id.clone())));
                v.push(row("Remove", Do::PluginRemove(id.clone())));
            }
            Page::Market(at) => {
                const EACH: usize = 6;
                let pages = self.plugs.offers.len().div_ceil(EACH).max(1);
                let at = at % pages;
                v.push(Item::Head("Marketplace".into()));
                if !self.plugs.word.is_empty() {
                    notes(&mut v, &self.plugs.word, true);
                }
                for o in self.plugs.offers.iter().skip(at * EACH).take(EACH) {
                    let (m, id) = (&o.manifest, &o.manifest.id);
                    let here = lib.manifest(id);
                    let button = match here {
                        None => Some(("Get", Do::PluginGet(id.clone()))),
                        Some(h) if lib.state(id).from == o.from && bbb_plugins::market::newer(&m.version, &h.version) => Some(("Update", Do::PluginGet(id.clone()))),
                        Some(_) if !lib.runs(id) => Some(("Turn on", Do::Go(Page::Allow(id.clone())))),
                        _ => None,
                    };
                    let act = if here.is_some() { Do::Go(Page::Plugin(id.clone())) } else { Do::PluginGet(id.clone()) };
                    let title = if o.from == bbb_plugins::market::BUILT_IN { m.name.clone() } else { format!("{}  –  {}", m.name, if m.author.is_empty() { "unknown author" } else { &m.author }) };
                    v.push(Item::Card { icon: bbb_plugins::icon(&m.icon).unwrap_or('\u{F0431}'), title, text: wrap(&m.description, 44, 3), button: button.map(|(n, d)| (n.to_string(), d)), act });
                }
                v.push(Item::Line);
                if pages > 1 {
                    v.push(go(format!("More ({} of {pages})", at + 1), Page::Market((at + 1) % pages)));
                }
                v.push(row("Make one with AI…", Do::PluginMake));
                v.push(plug(Page::Plugins));
            }
        }
        v
    }

    /// Everything that shapes the bar, one click away.
    pub fn settings_items(&self, island: Option<Island>) -> Vec<Item> {
        let c = &self.cfg;
        let islands = c.bar.style == BarStyle::Islands;
        let pct = |v: f32| format!("{}%", (v * 100.0).round());
        let mut v = vec![Item::Head("Bar settings".into())];
        v.push(go("Plugins…", Page::Plugins));
        v.push(row("Add or remove apps…", Do::PickApps));
        let whole = if islands { pct(c.look.scale) } else { format!("{} px", c.dock.tile) };
        v.push(step(if islands { "Whole bar" } else { "Icons" }, whole, Do::Size(None, -0.05), Do::Size(None, 0.05)));
        if let Some(i) = island.filter(|_| islands) {
            let name = short(&self.called(i), 16);
            v.push(step(format!("{name} height"), pct(self.island_height(i)), Do::Height(i, -0.05), Do::Height(i, 0.05)));
            v.push(step(format!("{name} length"), pct(self.island_length(i)), Do::Length(i, -0.05), Do::Length(i, 0.05)));
            v.push(Item::Step {
                label: format!("Move {}", if i.plugin_id().is_some() { short(&self.called(i), 20) } else { island_name(i).to_lowercase() }),
                value: String::new(),
                less: Do::Move(i, -1),
                more: Do::Move(i, 1),
                arrows: true,
            });
        }
        if islands {
            v.push(step("Gaps", format!("{}", c.bar.gap), Do::Gap(-2.0), Do::Gap(2.0)));
            v.push(go("Shape of the bubbles…", Page::Shape(false)));
            v.push(step("Glass", pct(c.look.tint), Do::Tint(-0.05), Do::Tint(0.05)));
        }
        v.push(Item::Row { label: "Reset sizes".into(), check: None, act: Do::ResetSizes, keep: true });
        if islands {
            v.push(Item::Row { label: "Reset islands to 100%".into(), check: None, act: Do::ResetIslands, keep: true });
        }
        if islands {
            v.push(Item::Head("Show".into()));
            for i in [Island::Disk, Island::Memory, Island::Cpu, Island::Network] {
                v.push(check(island_name(i), c.bar.order.contains(&i), Do::Show(i)));
            }
        }
        v.push(Item::Head("Look".into()));
        let style = |n: &str, s| (n.to_string(), c.bar.style == s, Do::Style(s));
        v.push(Item::Choice { label: "Style".into(), of: vec![style("Islands", BarStyle::Islands), style("Dock", BarStyle::Dock)] });
        let theme = |n: &str, t| (n.to_string(), c.look.theme == t, Do::Theme(t));
        v.push(Item::Choice { label: "Colours".into(), of: vec![theme("Plasma", Theme::Auto), theme("Dark", Theme::Dark), theme("Light", Theme::Light), theme("Custom…", Theme::Custom)] });
        if islands {
            v.push(Item::Lit { label: "Edge lights…".into(), act: Do::Go(Page::Lights) });
        }
        v.push(check("Icons grow under the pointer", if islands { c.bar.magnify } else { c.dock.magnification }, Do::Magnify));
        if islands && c.bar.magnify {
            v.push(step("Magnified icons", pct(c.bar.magnified), Do::Magnified(-0.05), Do::Magnified(0.05)));
        }
        if islands {
            v.push(check("Stack apps in two rows when they do not fit", c.bar.two_rows, Do::TwoRows));
        }
        v.push(check("Keep windows clear of the bar", c.bar.reserve_space, Do::Reserve));
        v.push(check("See open windows", c.bar.watch_windows, Do::WatchWindows));
        v.push(Item::Line);
        if self.screens().len() > 1 {
            v.push(row("Monitors…", Do::Monitors));
        }
        // The last row opens under the pointer when this comes from another menu, so it is a harmless one.
        v.push(row("Quit the bar", Do::Quit));
        v.push(row("Restart the bar", Do::Restart));
        v.push(row("Edit settings file", Do::EditConfig));
        v
    }

    /// Which monitors have the bar.
    pub fn monitor_items(&self, island: Option<Island>) -> Vec<Item> {
        let wanted = self.screens_wanted();
        let here = self.last_menu_at.and_then(|m| self.outs.get(m.0)).map(|o| o.output.clone());
        let mut v = vec![Item::Head("Show the bar on".into())];
        let mut this = None;
        for (output, name, model) in self.screens() {
            let mine = Some(&output) == here.as_ref();
            let label = format!("{} ({name}){}", short(&model, 28), if mine { " – this one" } else { "" });
            v.push(check(label, wanted.contains(&name), Do::Monitor(name.clone())));
            if mine {
                this = Some(name);
            }
        }
        v.push(Item::Line);
        v.push(Item::Row { label: "All monitors".into(), check: None, act: Do::AllMonitors, keep: true });
        if let Some(n) = this {
            v.push(Item::Row { label: "Only this one".into(), check: None, act: Do::OnlyMonitor(n), keep: true });
        }
        v.push(Item::Line);
        v.push(row("Back", Do::Settings(island)));
        v
    }

    /// The apps there was no room for on this screen: the open ones first.
    fn more_items(&self, oi: usize) -> Vec<Item> {
        let on: Vec<&str> = self.outs.get(oi).map(|o| o.spots.iter().filter_map(|s| if let Act::App(id) = &s.act { Some(id.as_str()) } else { None }).collect()).unwrap_or_default();
        let (open, closed): (Vec<_>, Vec<_>) = self.view_tasks().into_iter().filter(|t| !on.contains(&t.id.as_str())).partition(|t| !t.windows.is_empty());
        let mut v = vec![];
        for (head, list) in [("Open", open), ("Pinned", closed)] {
            if !list.is_empty() {
                v.push(Item::Head(head.into()));
                v.extend(list.into_iter().map(|t| row(short(&t.name, 44), Do::Launch(t.id))));
            }
        }
        if !v.is_empty() {
            v.push(Item::Line);
            v.push(row("Add or remove apps…", Do::PickApps));
        }
        v
    }
    pub fn open_more(&mut self) {
        let Some((oi, _, _)) = self.at else { return };
        let Some(r) = self.outs.get(oi).and_then(|o| o.spots.iter().find(|s| s.act == Act::More)).map(|s| s.r) else { return };
        let top = self.outs[oi].shape.islands.iter().find(|i| i.0 == Island::Apps).map_or(r.y, |i| i.1.y);
        let items = self.more_items(oi);
        if let (false, Some(qh)) = (items.is_empty(), self.qh.clone()) {
            self.open_menu(oi, Page::Other, items, (r.cx(), top), Some(Island::Apps), self.press_serial, &qh);
        }
    }

    /// Opens a menu above `at` (bar units on screen `oi`), closing any other.
    pub fn open_menu(&mut self, oi: usize, page: Page, items: Vec<Item>, at: (f32, f32), island: Option<Island>, serial: u32, qh: &QueueHandle<Self>) {
        self.close_menu();
        self.preview_close();
        self.panel_close();
        let (Some(xdg), Some(seat)) = (self.xdg.as_ref(), self.seat.as_ref()) else { return };
        let Some(o) = self.outs.get(oi) else { return };
        let z = self.zoom();
        let size = menu::measure(&items, &mut self.fonts);
        // As large as the bar, unless the screen is too low for that.
        let screen = self.outputs.info(&o.output).and_then(|i| i.logical_size).map_or(1080.0, |s| s.1 as f32);
        let mz = z.min((screen - self.strip() * z - 16.0) / size.1).max(0.5);
        let Ok(pos) = XdgPositioner::new(xdg) else { return };
        pos.set_size((size.0 * mz).ceil() as i32, (size.1 * mz).ceil() as i32);
        pos.set_anchor_rect((at.0 * z) as i32 - 1, (at.1 * z) as i32 - 1, 2, 2);
        pos.set_anchor(Anchor::Top);
        pos.set_gravity(Gravity::Top);
        pos.set_offset(0, -6);
        pos.set_constraint_adjustment(ConstraintAdjustment::SlideX | ConstraintAdjustment::SlideY | ConstraintAdjustment::FlipY);
        let surface = self.compositor.create_surface(qh);
        let Ok(popup) = Popup::from_surface(None, &pos, qh, surface, xdg) else { return };
        o.layer.get_popup(popup.xdg_popup());
        popup.xdg_popup().grab(seat, serial);
        popup.wl_surface().set_buffer_scale(o.scale);
        let effect = self.effects.as_ref().map(|m| m.get_background_effect(popup.wl_surface(), qh, crate::Fx));
        popup.wl_surface().commit();
        let zones = menu::layout(&items, size.0, &mut self.fonts);
        self.last_menu_at = Some((oi, at, serial));
        self.menu = Some(Menu {
            popup,
            effect,
            items,
            zones,
            size,
            scale: o.scale,
            zoom: mz,
            pool: None,
            hover: None,
            opened: Instant::now(),
            configured: false,
            dirty: true,
            still: None,
            lit: Instant::now(),
            island,
            page,
        });
        self.hover_to(None);
    }

    pub fn close_menu(&mut self) {
        if let Some(m) = self.menu.take() {
            m.popup.xdg_popup().destroy();
        }
    }

    /// Another page where the last one was.
    pub fn go(&mut self, page: Page, island: Option<Island>) {
        if matches!(page, Page::Market(_)) {
            let lists = self.cfg.plugins.lists.clone();
            self.plugs.look(&lists);
        }
        if let (Some((oi, at, _)), Some(qh)) = (self.last_menu_at, self.qh.clone()) {
            let (items, serial) = (self.page_items(&page, island), self.press_serial);
            self.open_menu(oi, page, items, at, island, serial, &qh);
        }
    }

    /// A plugin's news, if the menu is on a page that tells them.
    pub fn retell(&mut self) {
        if self.menu.as_ref().is_some_and(|m| matches!(m.page, Page::Plugins | Page::Plugin(_) | Page::Market(_))) {
            self.refill();
        }
    }

    /// Alt was pressed or let go: closing an app becomes ending it, and back.
    pub fn alt_follow(&mut self) {
        if self.menu.as_ref().is_some_and(|m| matches!(m.page, Page::App(_))) {
            self.refill();
        }
    }

    /// The settings with their new values, in the same place; opened anew if they need another height.
    fn refill(&mut self) {
        let Some(m) = &self.menu else { return };
        let (island, old, serial) = (m.island, m.size, self.press_serial);
        let page = m.page.clone();
        let items = self.page_items(&page, island);
        let size = menu::measure(&items, &mut self.fonts);
        if (size.1 - old.1).abs() > 0.5 || size.0 > old.0 {
            if let (Some((oi, at, _)), Some(qh)) = (self.last_menu_at, self.qh.clone()) {
                self.open_menu(oi, page, items, at, island, serial, &qh);
            }
            return;
        }
        let zones = menu::layout(&items, old.0, &mut self.fonts);
        if let Some(m) = &mut self.menu {
            m.zones = zones;
            m.items = items;
            m.dirty = true;
        }
    }

    pub fn draw_menu(&mut self) {
        let Some(m) = &mut self.menu else { return };
        let now = Instant::now();
        let lit = m.items.iter().any(|i| matches!(i, Item::Lit { .. }));
        let run = lit && !self.motion.reduced;
        if !m.configured || !(m.dirty || run && now.duration_since(m.lit) >= crate::LIGHT) {
            return;
        }
        let k = m.scale as f32 * m.zoom;
        let (pw, ph) = ((m.size.0 * m.zoom).ceil() as u32 * m.scale as u32, (m.size.1 * m.zoom).ceil() as u32 * m.scale as u32);
        let pal = theme::readable(self.pal);
        let still = m.still.take().filter(|s| !m.dirty && (s.width(), s.height()) == (pw.max(1), ph.max(1)));
        let mut pm = if let Some(s) = still {
            s
        } else {
            let Some(mut pm) = Pixmap::new(pw.max(1), ph.max(1)) else { return };
            let mut p = crate::paint::Painter { pm: &mut pm, k, fonts: &mut self.fonts, cache: &mut self.cache };
            menu::paint(&mut p, m, &pal, theme::trim(&self.cfg, 0.92));
            pm
        };
        if lit {
            m.still = run.then(|| pm.clone());
            let phase = if run { now.duration_since(self.lit).as_secs_f32() * 0.18 } else { 0.0 };
            let mut p = crate::paint::Painter { pm: &mut pm, k, fonts: &mut self.fonts, cache: &mut self.cache };
            menu::paint_lit(&mut p, m, &pal, phase);
        }
        m.lit = now;
        let pool = m.pool.get_or_insert_with(|| SlotPool::new((pw * ph * 4) as usize, &self.shm).expect("shared memory"));
        let Ok((buffer, canvas)) = pool.create_buffer(pw as i32, ph as i32, pw as i32 * 4, wl_shm::Format::Argb8888) else { return };
        for (d, s) in canvas.chunks_exact_mut(4).zip(pm.data().chunks_exact(4)) {
            d[0] = s[2];
            d[1] = s[1];
            d[2] = s[0];
            d[3] = s[3];
        }
        let surf = m.popup.wl_surface();
        if let (Some(e), Ok(region)) = (&m.effect, smithay_client_toolkit::compositor::Region::new(&self.compositor)) {
            let (w, h) = ((m.size.0 * m.zoom) as i32, (m.size.1 * m.zoom) as i32);
            let r = (14.0 * m.zoom) as i32;
            region.add(0, r, w, h - 2 * r);
            for dy in 0..r {
                let d = r as f32 - dy as f32 - 0.5;
                let inset = (r as f32 - (r as f32 * r as f32 - d * d).max(0.0).sqrt()).round() as i32;
                region.add(inset, dy, w - 2 * inset, 1);
                region.add(inset, h - 1 - dy, w - 2 * inset, 1);
            }
            e.set_blur_region(Some(region.wl_region()));
        }
        surf.set_buffer_scale(m.scale);
        surf.damage_buffer(0, 0, pw as i32, ph as i32);
        let _ = buffer.attach_to(surf);
        surf.commit();
        m.dirty = false;
    }

    /// How long until the light that runs in an open menu is due again.
    pub fn menu_due(&self, now: Instant) -> Option<std::time::Duration> {
        let m = self.menu.as_ref().filter(|m| m.configured && !self.motion.reduced && m.items.iter().any(|i| matches!(i, Item::Lit { .. })))?;
        Some(crate::LIGHT.saturating_sub(now.duration_since(m.lit)))
    }

    /// The pointer over the menu: which row is lit, and a click on it.
    pub fn menu_pointer(&mut self, x: f32, y: f32, click: Option<u32>) {
        let Some(m) = &mut self.menu else { return };
        let (x, y) = (x / m.zoom, y / m.zoom);
        let hit = m.zones.iter().position(|z| z.r.contains(x, y));
        if hit != m.hover {
            m.hover = hit;
            m.dirty = true;
        }
        let Some(button) = click else { return };
        // The release of the right click that opened it is not a choice.
        if button == crate::BTN_RIGHT && m.opened.elapsed().as_millis() < 300 {
            return;
        }
        let Some(menu::Zone { act, keep, .. }) = hit.and_then(|n| m.zones.get(n)).cloned() else { return };
        let (page, island) = (m.page.clone(), m.island);
        if !keep {
            self.close_menu();
        }
        let next = match &act {
            Do::Monitors => Some(Page::Monitors),
            Do::Settings(_) => Some(Page::Settings),
            Do::Go(p) => Some(p.clone()),
            Do::Theme(Theme::Custom) => {
                self.run_menu(act.clone());
                Some(Page::Theme)
            }
            _ => None,
        };
        if let Some(p) = next {
            return self.go(p, island);
        }
        self.run_menu(act);
        if keep && page != Page::Other {
            self.refill();
        }
    }

    pub fn run_menu(&mut self, act: Do) {
        let save = |app: &mut App| {
            app.cfg.repair();
            let _ = app.cfg.save(&config_path());
            app.apply_cfg();
        };
        match act {
            Do::Launch(id) => self.act(Act::App(id), crate::BTN_LEFT),
            Do::NewWindow(id) => self.apps.new_window(&id),
            Do::Exec(e) => {
                desk::run_exec(&e);
            }
            Do::Activate(uuid) => self.windows.activate(&uuid),
            Do::Close(uuid) => self.windows.close(&uuid),
            Do::CloseAll(id) => {
                for t in self.view_tasks().into_iter().filter(|t| t.id == id) {
                    for w in &t.windows {
                        self.windows.close(w);
                    }
                }
            }
            Do::Logo(l) => {
                match l {
                    Some(l) => self.cfg.bar.icons.insert("start".into(), l),
                    None => self.cfg.bar.icons.remove("start"),
                };
                save(self);
            }
            Do::LogoIcon => plugs::pick_logo(self.tx.clone(), false),
            Do::LogoFile => plugs::pick_logo(self.tx.clone(), true),
            Do::Kill(id) => {
                let windows: Vec<String> = self.view_tasks().into_iter().filter(|t| t.id == id).flat_map(|t| t.windows).collect();
                for p in self.windows.processes(&windows) {
                    unsafe { libc::kill(p as i32, libc::SIGKILL) };
                }
            }
            Do::Pin(id) => {
                if !self.pins.contains(&id) {
                    self.pins.push(id);
                }
                self.cfg.bar.pins = Some(self.pins.clone());
                save(self);
            }
            Do::PickApps => {
                // What is on the bar comes first, then everything else by name.
                let tasks = self.view_tasks();
                let mut all: Vec<_> = self.apps.all.values().filter(|a| self.pins.contains(&a.id) || !a.hidden && !a.name.is_empty()).collect();
                all.sort_by_key(|a| (tasks.iter().position(|t| t.id == a.id).unwrap_or(usize::MAX), a.name.to_lowercase()));
                let all = all.into_iter().map(|a| bbb_plugins::Choice { id: a.id.clone(), label: a.name.clone(), on: self.pins.contains(&a.id) }).collect();
                crate::plugs::pick_apps(self.tx.clone(), all);
            }
            Do::Unpin(id) => {
                self.pins.retain(|p| p != &id);
                self.cfg.bar.pins = Some(self.pins.clone());
                save(self);
            }
            Do::PlayPause => {
                let _ = self.media.send(sources::MediaCmd::PlayPause);
            }
            Do::Next => {
                let _ = self.media.send(sources::MediaCmd::Next);
            }
            Do::Previous => {
                let _ = self.media.send(sources::MediaCmd::Previous);
            }
            Do::Size(None, d) => {
                if self.cfg.bar.style == BarStyle::Dock {
                    self.cfg.dock.tile = (self.cfg.dock.tile as f32 * (1.0 + d * 2.0)).round() as u32;
                } else {
                    self.cfg.look.scale = ((self.cfg.look.scale + d) * 20.0).round() / 20.0;
                }
                save(self);
            }
            Do::Size(Some(i), d) => {
                let v = ((self.island_height(i) + d) * 20.0).round() / 20.0;
                if (v - 1.0).abs() < 1e-3 {
                    self.cfg.bar.heights.remove(i.key());
                } else {
                    self.cfg.bar.heights.insert(i.key().into(), v);
                }
                self.cfg.bar.sizes.remove(i.key());
                save(self);
            }
            Do::Height(i, d) => {
                let v = ((self.island_height(i) + d) * 20.0).round() / 20.0;
                if (v - 1.0).abs() < 1e-3 {
                    self.cfg.bar.heights.remove(i.key());
                } else {
                    self.cfg.bar.heights.insert(i.key().into(), v);
                }
                self.cfg.bar.sizes.remove(i.key());
                save(self);
            }
            Do::Length(i, d) => {
                let v = ((self.island_length(i) + d) * 20.0).round() / 20.0;
                if (v - 1.0).abs() < 1e-3 {
                    self.cfg.bar.lengths.remove(i.key());
                } else {
                    self.cfg.bar.lengths.insert(i.key().into(), v);
                }
                self.cfg.bar.sizes.remove(i.key());
                save(self);
            }
            Do::Gap(d) => {
                self.cfg.bar.gap += d;
                save(self);
            }
            Do::Shape(i, form) => {
                let b = &mut self.cfg.bar;
                match (i, form) {
                    (None, Some(f)) => {
                        b.shape = f;
                        b.shapes.clear();
                    }
                    (Some(i), Some(f)) => {
                        b.shapes.insert(i.key().into(), f);
                    }
                    (Some(i), None) => {
                        b.shapes.remove(i.key());
                    }
                    (None, None) => {}
                }
                save(self);
            }
            Do::Corner(d) => {
                self.cfg.bar.corner = ((self.cfg.bar.corner + d) * 10.0).round() / 10.0;
                save(self);
            }
            Do::Tint(d) => {
                self.cfg.look.tint = ((self.cfg.look.tint + d) * 20.0).round() / 20.0;
                save(self);
            }
            Do::Move(i, by) => {
                // Past its neighbour on the bar, skipping kinds that are not shown here yet.
                let shown = self.islands_shown();
                let to = shown.iter().position(|x| *x == i).and_then(|n| shown.get((n as i32 + by) as usize)).copied();
                let place = |o: &[Island], x: Island| o.iter().position(|y| *y == x);
                if let Some((a, b)) = to.and_then(|t| Some((place(&self.cfg.bar.order, i)?, place(&self.cfg.bar.order, t)?))) {
                    self.cfg.bar.order.swap(a, b);
                    save(self);
                }
            }
            Do::ResetSizes => {
                self.cfg.look.scale = 1.0;
                self.cfg.bar.gap = 8.0;
                self.cfg.bar.sizes.clear();
                self.cfg.bar.heights.clear();
                self.cfg.bar.lengths.clear();
                save(self);
            }
            Do::ResetIslands => {
                self.cfg.bar.sizes.clear();
                self.cfg.bar.heights.clear();
                self.cfg.bar.lengths.clear();
                save(self);
            }
            Do::Show(i) => {
                if self.cfg.bar.order.contains(&i) {
                    self.cfg.bar.order.retain(|x| *x != i);
                } else {
                    // Load islands go before the clock, as they come by default.
                    let at = self.cfg.bar.order.iter().position(|x| *x == Island::Status).unwrap_or(0);
                    self.cfg.bar.order.insert(at, i);
                }
                save(self);
            }
            Do::Style(s) => {
                self.cfg.bar.style = s;
                save(self);
            }
            Do::Magnify => {
                if self.cfg.bar.style == BarStyle::Dock {
                    self.cfg.dock.magnification = !self.cfg.dock.magnification;
                } else {
                    self.cfg.bar.magnify = !self.cfg.bar.magnify;
                }
                save(self);
            }
            Do::Magnified(d) => {
                self.cfg.bar.magnified = ((self.cfg.bar.magnified + d) * 20.0).round() / 20.0;
                save(self);
            }
            Do::Reserve => {
                self.cfg.bar.reserve_space = !self.cfg.bar.reserve_space;
                save(self);
            }
            Do::WatchWindows => {
                self.cfg.bar.watch_windows = !self.cfg.bar.watch_windows;
                save(self);
                self.restart = true;
            }
            Do::TwoRows => {
                self.cfg.bar.two_rows = !self.cfg.bar.two_rows;
                save(self);
            }
            Do::Theme(t) => {
                self.cfg.look.theme = t;
                save(self);
            }
            Do::EdgeLights(m) => {
                self.cfg.look.edge_lights = m;
                save(self);
            }
            Do::EdgeSpeed(d) => {
                self.cfg.look.edge_speed = ((self.cfg.look.edge_speed + d) * 4.0).round() / 4.0;
                save(self);
            }
            Do::Colour(p) => plugs::pick_colour(self.tx.clone(), p, p.now(&self.cfg.look.colours, &self.pal).hex()),
            Do::Colours(c, by_hand) => {
                if by_hand {
                    self.cfg.look.mine = c.clone();
                }
                self.cfg.look.colours = c;
                self.cfg.look.theme = Theme::Custom;
                save(self);
            }
            Do::AllMonitors => {
                self.cfg.bar.screens.clear();
                self.cfg.bar.all_screens = true;
                save(self);
            }
            Do::OnlyMonitor(n) => {
                self.cfg.bar.screens = vec![n];
                save(self);
            }
            Do::Monitor(n) => {
                let mut on = self.screens_wanted();
                if !on.contains(&n) {
                    on.push(n);
                } else if on.len() > 1 {
                    on.retain(|x| *x != n);
                } // else the last one stays: without a bar there would be no menu to bring it back.
                let all = self.screens().iter().all(|s| on.contains(&s.1));
                self.cfg.bar.screens = if all { vec![] } else { on };
                self.cfg.bar.all_screens |= all;
                save(self);
            }
            Do::PluginMenu(id, entry) => self.plugs.menu(&id, &entry),
            Do::PluginAllow(id) => {
                match self.plugs.lib.allow(&id) {
                    Ok(()) => {
                        let i = Island::plugin(&id);
                        if !self.cfg.bar.order.contains(&i) {
                            self.cfg.bar.order.push(i);
                        }
                    }
                    Err(e) => eprintln!("betterbottombar: {e}"),
                }
                self.plugs.sync(&id);
                save(self);
            }
            Do::PluginOff(id) => {
                if let Err(e) = self.plugs.lib.turn_off(&id) {
                    eprintln!("betterbottombar: {e}");
                }
                self.plugs.sync(&id);
                save(self);
            }
            Do::PluginRemove(id) => {
                let _ = self.plugs.lib.turn_off(&id);
                self.plugs.sync(&id);
                if let Err(e) = self.plugs.lib.remove(&id) {
                    eprintln!("betterbottombar: could not remove {id}: {e}");
                }
                let i = Island::plugin(&id);
                self.cfg.bar.order.retain(|x| *x != i);
                self.cfg.bar.sizes.remove(i.key());
                self.cfg.bar.heights.remove(i.key());
                self.cfg.bar.lengths.remove(i.key());
                self.cfg.bar.inside.retain(|k, at| *k != id && at != i.key());
                save(self);
            }
            Do::PluginInside(id, at) => {
                match at {
                    Some(i) => {
                        // Never one in another in the first.
                        if let Some(host) = i.plugin_id() {
                            self.cfg.bar.inside.remove(host);
                        }
                        let me = Island::plugin(&id);
                        self.cfg.bar.inside.retain(|_, k| k != me.key());
                        self.cfg.bar.inside.insert(id, i.key().into());
                    }
                    None => {
                        self.cfg.bar.inside.remove(&id);
                    }
                }
                save(self);
            }
            Do::PluginAsk(id, key) => self.plugs.ask(&id, &key),
            Do::PluginSet(id, key, v) => self.plugs.set(&id, &key, v),
            Do::PluginGet(id) => self.plugs.get(&id),
            Do::PluginFolder(id) => {
                desk::run_app(&["xdg-open", &self.plugs.lib.dir(&id).to_string_lossy()]);
            }
            Do::PluginMake => self.plugs.wish(),
            // Pages are turned before it comes to this.
            Do::Settings(_) | Do::Monitors | Do::Go(_) => {}
            Do::EditConfig => {
                desk::run_app(&["xdg-open", &config_path().to_string_lossy()]);
            }
            Do::SystemSettings => {
                desk::run_app(&["systemsettings"]);
            }
            Do::Restart => self.restart = true,
            Do::Quit => self.exit = true,
            Do::Lock => {
                desk::run(&["loginctl", "lock-session"]);
            }
            Do::Sleep => {
                desk::run(&["systemctl", "suspend"]);
            }
            Do::LogOut => logout("promptLogout"),
            Do::Reboot => logout("promptReboot"),
            Do::PowerOff => logout("promptShutDown"),
        }
        self.changed();
    }

    /// A setting changed from inside: colours, motion, pins and sizes follow at once.
    pub fn apply_cfg(&mut self) {
        self.pal = desk::palette(&self.cfg);
        self.motion = motion_of(&self.cfg);
        self.pins = pins(&self.cfg, &self.apps);
        self.cache.clear();
        self.screens_changed = true;
        self.fit_layers();
    }
}

/// Plasma's own confirmation, with its countdown and its cancel.
fn logout(what: &'static str) {
    std::thread::spawn(move || {
        if let Ok(c) = zbus::blocking::Connection::session() {
            let _ = c.call_method(Some("org.kde.LogoutPrompt"), "/LogoutPrompt", Some("org.kde.LogoutPrompt"), what, &());
        }
    });
}

impl PopupHandler for App {
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, popup: &Popup, c: PopupConfigure) {
        self.panel_placed(popup, c.position.0);
        if let Some(m) = &mut self.menu {
            if &m.popup == popup {
                m.configured = true;
                m.dirty = true;
            }
        }
        if let Some(p) = self.preview.as_mut().filter(|p| &p.popup == popup) {
            p.configured = true;
            p.dirty = true;
        }
    }
    fn done(&mut self, _: &Connection, _: &QueueHandle<Self>, popup: &Popup) {
        if self.menu.as_ref().is_some_and(|m| &m.popup == popup) {
            self.close_menu();
        }
        if self.preview.as_ref().is_some_and(|p| &p.popup == popup) {
            self.preview_close();
        }
        if self.panel_is(popup.wl_surface()) {
            self.panel_close();
        }
    }
}

/// The xdg shell wants this, though the bar opens menus only, never windows.
impl WindowHandler for App {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window) {}
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window, _: WindowConfigure, _: u32) {}
}
