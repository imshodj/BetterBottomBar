//! `BarStyle::Dock`: one shelf of apps that magnify under the pointer, folders and the Trash behind a
//! separator. Its geometry and motion are those of cupertino-dock (`qml/DockWindow.qml`, `DockItem.qml`):
//! a sine displacement field centred on the pointer, so the icon under it never slides away.

use crate::bar::{Act, Spot};
use crate::paint::Painter;
use crate::{App, Shape};
use smooth_core::color::Color;
use smooth_core::config::Dock;
use smooth_core::rect;
use smooth_motion::{Animated, Spring};
use std::f32::consts::PI;
use std::time::Instant;
use tiny_skia::Pixmap;

pub const MARGIN: f32 = 5.0;
const CELL: f32 = 1.07;
const SEP_UNIT: f32 = 0.34;
const LABEL_H: f32 = 26.0;
const LABEL_GAP: f32 = 13.0;

pub struct Geo {
    pub tile: f32,
    pub cell: f32,
    pub pad: f32,
    pub bar: f32,
    pub radius: f32,
    pub max_scale: f32,
    pub reach: f32,
    pub amp: f32,
}

pub fn geo(d: &Dock, tile: f32) -> Geo {
    let cell = tile * CELL;
    let pad = (tile * 0.16).max(6.0);
    let bar = tile + pad * 2.0;
    let max_scale = if d.magnification { (d.magnified as f32 / tile).max(1.0) } else { 1.0 };
    let reach = cell * 3.0;
    Geo { tile, cell, pad, bar, radius: bar * 0.31, max_scale, reach, amp: (max_scale - 1.0) * reach * 2.0 / PI }
}

/// Height of the surface in bar units: room for a magnified icon and its name, or a bounce.
pub fn height(d: &Dock, tile: f32) -> f32 {
    let g = geo(d, tile);
    MARGIN + g.pad + (g.tile * g.max_scale + LABEL_GAP + LABEL_H).max(g.tile * 1.72) + 4.0
}
/// What windows keep clear of.
pub fn reserved(d: &Dock, tile: f32) -> f32 {
    geo(d, tile).bar + MARGIN
}

enum Tile {
    App { id: String, name: String, icon: String, running: bool, alert: bool },
    Start,
    Sep,
    Folder(String),
    Trash,
}

impl Tile {
    fn key(&self) -> String {
        match self {
            Tile::App { id, .. } => id.clone(),
            Tile::Start => "launchpad".into(),
            Tile::Sep => "sep".into(),
            Tile::Folder(p) => format!("dir:{p}"),
            Tile::Trash => "trash".into(),
        }
    }
    fn name(&self) -> String {
        match self {
            Tile::App { name, .. } => name.clone(),
            Tile::Start => "Launchpad".into(),
            Tile::Sep => String::new(),
            Tile::Folder(p) => std::path::Path::new(p).file_name().map_or(p.clone(), |n| n.to_string_lossy().into()),
            Tile::Trash => "Trash".into(),
        }
    }
    fn icon(&self) -> String {
        match self {
            Tile::App { icon, .. } => icon.clone(),
            Tile::Start => "view-app-grid".into(),
            Tile::Sep => String::new(),
            Tile::Folder(p) => {
                let dl = crate::desk::home().join("Downloads");
                if std::path::Path::new(p) == dl {
                    "folder-download".into()
                } else {
                    "folder".into()
                }
            }
            Tile::Trash => {
                let full = std::fs::read_dir(crate::desk::home().join(".local/share/Trash/files")).map_or(false, |mut d| d.next().is_some());
                if full {
                    "user-trash-full".into()
                } else {
                    "user-trash".into()
                }
            }
        }
    }
    fn act(&self) -> Act {
        match self {
            Tile::App { id, .. } => Act::App(id.clone()),
            Tile::Start => Act::Start,
            Tile::Sep => Act::None,
            Tile::Folder(p) => Act::Open(p.clone()),
            Tile::Trash => Act::Open("trash:/".into()),
        }
    }
}

fn warp(x: f32, pointer: f32, mag: f32, g: &Geo) -> f32 {
    let t = ((x - pointer) / g.reach).clamp(-1.0, 1.0);
    x + mag * g.amp * (t * PI / 2.0).sin()
}

impl App {
    /// The size icons have now: while the separator is dragged it follows the pointer.
    pub fn dock_tile(&self) -> f32 {
        self.resizing.map_or(self.cfg.dock.tile as f32, |r| r.live)
    }

    fn dock_tiles(&self) -> Vec<Tile> {
        let tasks = self.view_tasks();
        let mut out = vec![];
        let mut had_start = false;
        for id in &self.pins {
            if id == "launchpad" {
                out.push(Tile::Start);
                had_start = true;
            } else if let Some(t) = tasks.iter().find(|t| &t.id == id) {
                out.push(Tile::App { id: t.id.clone(), name: t.name.clone(), icon: t.icon.clone(), running: !t.windows.is_empty(), alert: t.alert });
            }
        }
        if !had_start {
            out.insert(0, Tile::Start);
        }
        let unpinned: Vec<_> = tasks.iter().filter(|t| !self.pins.contains(&t.id)).collect();
        if !unpinned.is_empty() {
            out.push(Tile::Sep);
            for t in unpinned {
                out.push(Tile::App { id: t.id.clone(), name: t.name.clone(), icon: t.icon.clone(), running: true, alert: t.alert });
            }
        }
        if !self.cfg.dock.folders.is_empty() || self.cfg.dock.trash {
            out.push(Tile::Sep);
            out.extend(self.cfg.dock.folders.iter().map(|f| Tile::Folder(f.clone())));
            if self.cfg.dock.trash {
                out.push(Tile::Trash);
            }
        }
        out
    }

    pub fn paint_dock(&mut self, oi: usize, pm: &mut Pixmap, k: f32, w: f32, h: f32, now: Instant) -> (Vec<Spot>, Shape) {
        let d = self.cfg.dock.clone();
        let g = geo(&d, self.dock_tile());
        let tiles = self.dock_tiles();
        let dark = self.pal.dark;

        // The pointer, if it is over this dock.
        let here = self.at.filter(|a| a.0 == oi && self.outs[oi].shape.input.iter().any(|r| r.contains(a.1, a.2)));
        let key = format!("mag:{oi}");
        let want = if here.is_some() && d.magnification && self.resizing.is_none() { 1.0 } else { 0.0 };
        let spring = (!self.motion.reduced).then(|| Spring::new(30.0, 1.0));
        let m = self.anims.entry(key).or_insert_with(|| Animated::new(0.0));
        if (m.target() - want).abs() > 1e-3 {
            m.go(now, want, spring);
        }
        let mag = m.value(now);
        if let Some(a) = here {
            self.dock_pointer = a.1;
        }
        let pointer = self.dock_pointer;

        // Lay the tiles out at rest, then bend the line through the field.
        let total: f32 = tiles.iter().map(|t| if matches!(t, Tile::Sep) { SEP_UNIT } else { 1.0 } * g.cell).sum();
        let mut at = ((w - total) / 2.0).max(0.0);
        let b0 = at;
        let mut slots = vec![];
        for t in &tiles {
            let len = if matches!(t, Tile::Sep) { SEP_UNIT } else { 1.0 } * g.cell;
            let (a, b) = (warp(at, pointer, mag, &g), warp(at + len, pointer, mag, &g));
            slots.push((a, b));
            at += len;
        }
        let (bar_x0, bar_x1) = (warp(b0, pointer, mag, &g) - g.pad * 0.8, warp(at, pointer, mag, &g) + g.pad * 0.8);
        let bar = rect(bar_x0, h - MARGIN - g.bar, bar_x1 - bar_x0, g.bar);

        // cupertino-dock's glass, over KWin's blur.
        let own = self.cfg.look.theme == smooth_core::config::Theme::Custom;
        let pal = self.pal;
        let (fill, rim, hair) = if own {
            (pal.tint.0, pal.rim, Color::BLACK.alpha(if dark { 0.5 } else { 0.16 }))
        } else if dark {
            (Color { r: 0.11, g: 0.11, b: 0.12, a: 0.44 }, Color::WHITE.alpha(0.24), Color::BLACK.alpha(0.5))
        } else {
            (Color { r: 0.96, g: 0.96, b: 0.97, a: 0.42 }, Color::WHITE.alpha(0.6), Color::BLACK.alpha(0.16))
        };
        let mut spots = vec![];
        let mut shape = Shape::default();
        let mut top = bar.y;
        let rest_px = (g.tile * k).round() as u32;
        let big_px = (g.tile * g.max_scale * k).round() as u32;
        let hovered = here.and_then(|a| slots.iter().position(|(x0, x1)| a.1 >= *x0 && a.1 < *x1));
        let mut label: Option<(String, f32, f32)> = None;
        let lifts: std::collections::HashMap<String, f32> = self.starting.keys().map(|id| (id.clone(), self.bounce(id, now))).collect();
        {
            let mut p = Painter { pm, k, fonts: &mut self.fonts, cache: &mut self.cache };
            let trim = crate::theme::trim(&self.cfg, 0.8);
            let foot = if trim.is_some() { pal.tint.1 } else { fill };
            p.panel(bar, g.radius.into(), (fill, foot), rim, Some(hair), 0.28 / 0.3, trim);
            for (i, t) in tiles.iter().enumerate() {
                let (a, b) = slots[i];
                let len = b - a;
                let cx = (a + b) / 2.0;
                if matches!(t, Tile::Sep) {
                    let line = rect(cx - 0.5, bar.y + g.pad * 0.7, 1.0, g.bar - g.pad * 1.4);
                    p.fill(
                        line,
                        0.5,
                        if own {
                            pal.text.alpha(0.28)
                        } else if dark {
                            Color::WHITE.alpha(0.28)
                        } else {
                            Color::BLACK.alpha(0.22)
                        },
                    );
                    spots.push(Spot { r: rect(a, bar.y, len, g.bar), key: "sep".into(), act: Act::None, radius: 0.0, glow: false });
                    continue;
                }
                let size = len / CELL;
                // A launch bounces: up and down every 0.66 s, until the window is there and it lands.
                let lift = if let Tile::App { id, .. } = t { lifts.get(id).copied().unwrap_or(0.0) * g.tile * 0.72 } else { 0.0 };
                let bottom = h - MARGIN - g.pad - lift;
                let r = rect(cx - size / 2.0, bottom - size, size, size);
                top = top.min(r.y);
                let name = t.icon();
                let px = if (size - g.tile).abs() < 0.05 { rest_px } else { big_px };
                let img = match (t, self.cfg.bar.icons.get("start")) {
                    (Tile::Start, Some(l)) => self.icons.logo(l, px, self.pal.text, self.pal.accent),
                    // Its theme icon is a dark symbol, lost on dark glass; the bar's own mark is not.
                    (Tile::Start, None) => None,
                    _ => self.icons.get(&name, px),
                };
                match img {
                    Some(img) => p.image(&img, r, 1.0, 1.0),
                    None if matches!(t, Tile::Start) => crate::bar::mark(&mut p, r, &self.pal),
                    None => {
                        p.fill(r.inset(size * 0.06, size * 0.06), size * 0.22, self.pal.accent);
                        let l: String = t.name().chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
                        p.text(&l, r, size * 0.45, 700, self.pal.on_accent, 0.5);
                    }
                }
                if let Tile::App { running: true, alert, .. } = t {
                    let ds = (g.tile * 0.07).round().max(3.0);
                    let c = if *alert {
                        self.pal.warn
                    } else if own {
                        pal.text.alpha(0.85)
                    } else if dark {
                        Color::WHITE.alpha(0.85)
                    } else {
                        Color::BLACK.alpha(0.75)
                    };
                    p.circle(cx, h - MARGIN - g.pad / 2.0, ds / 2.0, c);
                }
                if hovered == Some(i) && mag > 0.3 {
                    label = Some((t.name(), cx, h - (MARGIN + g.pad + size + lift + LABEL_GAP)));
                }
                spots.push(Spot { r: rect(a, r.y, len, h - r.y), key: t.key(), act: t.act(), radius: 0.0, glow: false });
            }
            if let Some((name, cx, bottom)) = label {
                let tw = p.fonts.measure(&name, 13.0, 500).0;
                let lr = rect((cx - tw / 2.0 - 11.0).round(), bottom - LABEL_H, (tw + 22.0).ceil(), LABEL_H);
                p.glass_style(lr, 7.0, (fill.alpha((fill.a + 0.3).min(0.97)), fill.alpha((fill.a + 0.3).min(0.97))), rim, Some(hair), 0.6);
                p.text(
                    &name,
                    lr,
                    13.0,
                    500,
                    if own {
                        pal.text
                    } else if dark {
                        Color::WHITE
                    } else {
                        Color::BLACK.alpha(0.85)
                    },
                    0.5,
                );
                shape.blur.push((lr, 7.0.into()));
            }
        }
        shape.blur.insert(0, (bar, g.radius.into()));
        // Clicks land on the shelf, and on the icons where they grow out of it.
        let reach_top = if mag > 0.01 { top.min(bar.y) } else { bar.y };
        shape.input.push(rect(bar.x, reach_top, bar.w, h - reach_top));
        (spots, shape)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Resize {
    pub from_y: f32,
    pub from_tile: f32,
    pub live: f32,
}
