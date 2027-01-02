//! Drawing on the CPU: glass, rings, charts, text and pictures, in physical pixels.
//!
//! The bar paints itself into a shared-memory buffer; KWin only adds the blur behind it.

use crate::outline::Outline;
use crate::trim::Trim;
use bbb_core::color::Color;
use bbb_core::config::Rgb;
use bbb_core::{rect, Rect};
use cosmic_text::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping, SwashCache, Weight};
use std::collections::HashMap;
use tiny_skia::{FillRule, GradientStop, LinearGradient, Mask, Paint, PathBuilder, Pixmap, Point, Shader, Stroke, Transform};

/// Smooth noise, 0 – 1, the same for the same place and time.
fn noise(x: f32, y: f32) -> f32 {
    let h = |x: i32, y: i32| {
        let n = (x.wrapping_mul(374761393).wrapping_add(y.wrapping_mul(668265263))) as u32;
        let n = (n ^ (n >> 13)).wrapping_mul(1274126177);
        ((n ^ (n >> 16)) & 0xffff) as f32 / 65535.0
    };
    let (x0, y0) = (x.floor(), y.floor());
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let (fx, fy) = (s(x - x0), s(y - y0));
    let (i, j) = (x0 as i32, y0 as i32);
    let m = |a: f32, b: f32, t: f32| a + (b - a) * t;
    m(m(h(i, j), h(i + 1, j), fx), m(h(i, j + 1), h(i + 1, j + 1), fx), fy)
}

fn heat_color(v: u8) -> Color {
    let t = v as f32 / 255.0;
    if t < 0.33 {
        Color { r: t * 3.0, g: 0.0, b: 0.0, a: 1.0 }
    } else if t < 0.66 {
        Color { r: 1.0, g: (t - 0.33) * 3.0, b: 0.0, a: 1.0 }
    } else {
        Color { r: 1.0, g: 1.0, b: (t - 0.66) * 3.0, a: 1.0 }
    }
}

/// One step of Fire 2012: every cell cools a little, heat rises, and now and then a spark falls near the start.
pub fn step_fire(heat: &mut [u8], seed: u32) {
    if heat.len() < 8 {
        return;
    }
    let roll = |n: u32| {
        let n = (seed ^ n.wrapping_mul(0x9e37_79b9)).wrapping_mul(0x85eb_ca6b);
        let n = (n ^ (n >> 13)).wrapping_mul(0xc2b2_ae35);
        n ^ (n >> 16)
    };
    for (i, h) in heat.iter_mut().enumerate() {
        *h = h.saturating_sub((roll(i as u32) % 19) as u8);
    }
    for i in (2..heat.len()).rev() {
        heat[i] = ((heat[i - 1] as u16 + 2 * heat[i - 2] as u16) / 3) as u8;
    }
    if roll(1000) % 255 < 130 {
        let at = (roll(1001) % 6) as usize;
        heat[at] = heat[at].saturating_add(140 + (roll(1002) % 90) as u8);
    }
}

fn bounce(phase: f32) -> (f32, f32) {
    let x = phase.rem_euclid(2.0);
    if x < 1.0 {
        (x, 1.0)
    } else {
        (2.0 - x, -1.0)
    }
}

fn band(along: f32, head: f32, width: f32) -> f32 {
    let d = (along - head).rem_euclid(1.0);
    let d = d.min(1.0 - d);
    (1.0 - d / width).clamp(0.0, 1.0)
}

#[allow(clippy::too_many_arguments)]
fn rim_tone(mode: Rgb, along: f32, drift: f32, slot: i32, phase: f32, tick: i32, rest: Color, lit: Color, heat: &[u8], spark: &dyn Fn(i32, i32) -> f32, hue: &dyn Fn(f32) -> Color) -> Color {
    let (head, dir) = bounce(phase);
    let trail = |width: f32| {
        let behind = ((head - along) * dir).rem_euclid(1.0);
        if behind < width {
            1.0 - behind / width
        } else {
            0.0
        }
    };
    match mode {
        Rgb::Flow => hue(drift + phase),
        Rgb::Rainbow => hue(along + phase),
        Rgb::Gradient => {
            let t = 0.5 + 0.5 * ((along + phase) * std::f32::consts::TAU).sin();
            rest.mix(lit, t)
        }
        Rgb::Chase => {
            let glow = (1.0 - (drift - phase).rem_euclid(1.0) * 6.0).clamp(0.0, 1.0);
            rest.mix(hue(phase + drift * 0.15), glow)
        }
        Rgb::Theater => {
            if (slot + tick).rem_euclid(3) == 0 {
                lit
            } else {
                rest.alpha(0.2)
            }
        }
        Rgb::Scanner => rest.mix(lit, trail(0.28).max(band(along, head, 0.03))),
        Rgb::Meteor => {
            let h = phase.rem_euclid(1.0);
            let behind = (h - along).rem_euclid(1.0);
            let fade = if behind < 0.4 { (1.0 - behind / 0.4) * (0.45 + 0.55 * spark(slot, tick / 3)) } else { 0.0 };
            rest.mix(lit, fade)
        }
        Rgb::Comet => {
            let h = phase.rem_euclid(1.0);
            let behind = (h - along).rem_euclid(1.0);
            let fade = if behind < 0.32 { (1.0 - behind / 0.32).powf(1.6) } else { 0.0 };
            rest.mix(Color::WHITE.mix(lit, 0.4), fade)
        }
        Rgb::Sinelon => {
            let wave = ((along - phase) * std::f32::consts::TAU).sin().max(0.0).powf(4.0);
            rest.mix(lit, wave)
        }
        Rgb::Pulse => {
            let glow = band(along, phase.rem_euclid(1.0), 0.16);
            rest.mix(lit.mix(Color::WHITE, 0.35), glow * glow)
        }
        Rgb::Ripple => {
            let wave = ((along * 3.0 - phase * 2.0) * std::f32::consts::TAU).sin();
            let glow = wave.max(0.0).powf(2.0) * (1.0 - (phase.rem_euclid(1.0) * 0.3));
            rest.mix(lit, glow)
        }
        Rgb::Bpm => {
            // Timed pulses on the outline. This does not listen to sound.
            let beat = (0.5 + 0.5 * (phase * std::f32::consts::TAU * 2.0).sin()).powf(3.0);
            let stripe = 0.5 + 0.5 * ((along * 4.0 - phase) * std::f32::consts::TAU).sin();
            rest.mix(hue(phase * 0.2 + along), beat * stripe)
        }
        Rgb::Sparkle => {
            if spark(slot, tick) > 0.86 {
                Color::WHITE.mix(hue(spark(slot, tick) + phase), 0.45)
            } else {
                rest.alpha(0.55)
            }
        }
        Rgb::Fire => {
            if heat.is_empty() {
                rest
            } else {
                // `along` is 0 at the middle of the bottom edge: it burns up both sides from there.
                let far = along.min(1.0 - along) * 2.0;
                let v = heat[((far * heat.len() as f32) as usize).min(heat.len() - 1)];
                rest.mix(heat_color(v), (v as f32 / 90.0).min(1.0))
            }
        }
        _ => rest,
    }
}

pub fn skia(c: Color) -> tiny_skia::Color {
    tiny_skia::Color::from_rgba(c.r.clamp(0.0, 1.0), c.g.clamp(0.0, 1.0), c.b.clamp(0.0, 1.0), c.a.clamp(0.0, 1.0)).unwrap_or(tiny_skia::Color::TRANSPARENT)
}

fn paint(c: Color) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(skia(c));
    p.anti_alias = true;
    p
}

pub fn rrect(r: Rect, radius: f32) -> Option<tiny_skia::Path> {
    let rad = radius.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
    if r.w <= 0.0 || r.h <= 0.0 {
        return None;
    }
    // A circle is about 0.5523 of the radius away from its corner, as a cubic.
    let k = rad * 0.4477;
    let (x0, y0, x1, y1) = (r.x, r.y, r.x + r.w, r.y + r.h);
    let mut pb = PathBuilder::new();
    pb.move_to(x0 + rad, y0);
    pb.line_to(x1 - rad, y0);
    pb.cubic_to(x1 - k, y0, x1, y0 + k, x1, y0 + rad);
    pb.line_to(x1, y1 - rad);
    pb.cubic_to(x1, y1 - k, x1 - k, y1, x1 - rad, y1);
    pb.line_to(x0 + rad, y1);
    pb.cubic_to(x0 + k, y1, x0, y1 - k, x0, y1 - rad);
    pb.line_to(x0, y0 + rad);
    pb.cubic_to(x0, y0 + k, x0 + k, y0, x0 + rad, y0);
    pb.close();
    pb.finish()
}

/// Text shaped once and kept: the bar asks for the same few strings over and over.
pub struct Fonts {
    pub sys: FontSystem,
    cache: SwashCache,
    shaped: HashMap<(String, u32, u16, bool), Buffer>,
    family: String,
    symbols: Option<String>,
}

impl Fonts {
    pub fn new(family: &str) -> Self {
        let mut sys = FontSystem::new();
        let symbols =
            sys.db().faces().flat_map(|f| f.families.iter().map(|(n, _)| n.clone())).filter(|n| n.contains("Nerd Font")).min_by_key(|n| (!n.starts_with("Symbols"), !n.ends_with("Propo"), n.len()));
        let family =
            if family.is_empty() { sys.db().faces().find(|f| f.families.iter().any(|(n, _)| n == "Noto Sans")).map_or("sans-serif".into(), |_| "Noto Sans".into()) } else { family.to_string() };
        let _ = sys.db_mut();
        Self { sys, cache: SwashCache::new(), shaped: HashMap::new(), family, symbols }
    }

    fn buffer(&mut self, s: &str, px: f32, weight: u16, glyph: bool) -> &mut Buffer {
        let key = (s.to_string(), px.to_bits(), weight, glyph);
        if self.shaped.len() > 600 {
            self.shaped.clear();
        }
        let Fonts { sys, shaped, family, symbols, .. } = self;
        shaped.entry(key).or_insert_with(|| {
            let mut b = Buffer::new(sys, Metrics::new(px, (px * 1.3).ceil()));
            let fam = match (glyph, symbols.as_deref()) {
                (true, Some(n)) => Family::Name(n),
                _ => Family::Name(family.as_str()),
            };
            let attrs = Attrs::new().family(fam).weight(Weight(weight));
            b.set_size(None, None);
            b.set_text(s, &attrs, Shaping::Advanced, None);
            b.shape_until_scroll(sys, false);
            b
        })
    }

    /// Width and line height, in the pixels the size was given in.
    pub fn measure(&mut self, s: &str, px: f32, weight: u16) -> (f32, f32) {
        self.size_of(s, px, weight, false)
    }
    fn size_of(&mut self, s: &str, px: f32, weight: u16, glyph: bool) -> (f32, f32) {
        let b = self.buffer(s, px, weight, glyph);
        let w = b.layout_runs().map(|r| r.line_w).fold(0.0, f32::max);
        (w, b.metrics().line_height)
    }
    fn draw(&mut self, s: &str, px: f32, weight: u16, glyph: bool, col: cosmic_text::Color, f: impl FnMut(i32, i32, u32, u32, cosmic_text::Color)) {
        self.buffer(s, px, weight, glyph);
        let key = (s.to_string(), px.to_bits(), weight, glyph);
        let Fonts { sys, cache, shaped, .. } = self;
        if let Some(b) = shaped.get_mut(&key) {
            b.draw(sys, cache, col, f);
        }
    }
}

pub struct Painter<'a> {
    pub pm: &'a mut Pixmap,
    pub k: f32,
    pub fonts: &'a mut Fonts,
    pub cache: &'a mut Cache,
}

impl<'a> Painter<'a> {
    fn px(&self, r: Rect) -> Rect {
        rect(r.x * self.k, r.y * self.k, r.w * self.k, r.h * self.k)
    }

    pub fn fill(&mut self, r: Rect, radius: f32, c: Color) {
        if let Some(p) = rrect(self.px(r), radius * self.k) {
            self.pm.fill_path(&p, &paint(c), FillRule::Winding, Transform::identity(), None);
        }
    }

    /// A filled outline, such as the glow of a button in a bubble of that form.
    pub fn fill_form(&mut self, r: Rect, o: Outline, c: Color) {
        if let Some(p) = o.scaled(self.k).path(self.px(r), self.k) {
            self.pm.fill_path(&p, &paint(c), FillRule::Winding, Transform::identity(), None);
        }
    }

    /// Glass: a tint that darkens towards the bottom, a rim of light, a soft shadow.
    /// What is behind it is blurred by KWin.
    pub fn glass(&mut self, r: Rect, form: Outline, tint: (Color, Color), rim: Color, hairline: Option<Color>, shadow: f32, trim: Option<Trim>) {
        let k = self.k;
        let pr = self.px(r);
        let form = form.scaled(k);
        // The shadow: a few widening, fading outlines stand in for a blur.
        if shadow > 0.0 {
            for i in (1..=6).rev() {
                let d = i as f32 * 1.6 * k;
                let s = rect(pr.x - d * 0.6, pr.y - d * 0.35 + 2.0 * k, pr.w + d * 1.2, pr.h + d * 1.2);
                if let Some(p) = form.grown(d).path(s, k) {
                    let a = shadow * 0.055 * (7 - i) as f32 / 6.0;
                    self.pm.fill_path(&p, &paint(Color::BLACK.alpha(a)), FillRule::Winding, Transform::identity(), None);
                }
            }
        }
        if let Some(t) = trim {
            return crate::trim::carve(self.pm, pr, form, tint, t, k);
        }
        if let Some(hc) = hairline {
            let outer = rect(pr.x - 0.5 * k, pr.y - 0.5 * k, pr.w + k, pr.h + k);
            if let Some(path) = form.grown(0.5 * k).path(outer, k) {
                self.pm.stroke_path(&path, &paint(hc), &Stroke { width: k.max(1.0), ..Default::default() }, Transform::identity(), None);
            }
        }
        let Some(path) = form.path(pr, k) else { return };
        // Whatever the shadow left under the glass would darken it twice.
        let mut clear = Paint::default();
        clear.blend_mode = tiny_skia::BlendMode::Clear;
        clear.anti_alias = true;
        self.pm.fill_path(&path, &clear, FillRule::Winding, Transform::identity(), None);
        let shader = LinearGradient::new(
            Point::from_xy(0.0, pr.y),
            Point::from_xy(0.0, pr.y + pr.h),
            vec![GradientStop::new(0.0, skia(tint.0)), GradientStop::new(1.0, skia(tint.1))],
            tiny_skia::SpreadMode::Pad,
            Transform::identity(),
        )
        .unwrap_or(Shader::SolidColor(skia(tint.0)));
        let mut p = Paint::default();
        p.shader = shader;
        p.anti_alias = true;
        self.pm.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
        // The rim is brightest at the top, where light would fall.
        let inner = rect(pr.x + 0.5 * k, pr.y + 0.5 * k, pr.w - k, pr.h - k);
        if let Some(path) = form.grown(-0.5 * k).path(inner, k) {
            let shader = LinearGradient::new(
                Point::from_xy(0.0, pr.y),
                Point::from_xy(0.0, pr.y + pr.h),
                vec![GradientStop::new(0.0, skia(rim)), GradientStop::new(0.55, skia(rim.alpha(rim.a * 0.35))), GradientStop::new(1.0, skia(rim.alpha(rim.a * 0.6)))],
                tiny_skia::SpreadMode::Pad,
                Transform::identity(),
            )
            .unwrap_or(Shader::SolidColor(skia(rim)));
            let mut p = Paint::default();
            p.shader = shader;
            p.anti_alias = true;
            self.pm.stroke_path(&path, &p, &Stroke { width: k.max(1.0), ..Default::default() }, Transform::identity(), None);
        }
    }

    /// The rainbow from left to right, as far along as `phase` says, for a light behind something.
    pub fn rainbow(&mut self, r: Rect, radius: f32, phase: f32, alpha: f32) {
        let pr = self.px(r);
        let stops = (0..=12).map(|n| n as f32 / 12.0).map(|t| GradientStop::new(t, skia(Color::from_hsl((t + phase).rem_euclid(1.0) * 360.0, 0.85, 0.58).alpha(alpha)))).collect();
        let shader = LinearGradient::new(Point::from_xy(pr.x, pr.y), Point::from_xy(pr.right(), pr.y), stops, tiny_skia::SpreadMode::Pad, Transform::identity());
        if let (Some(path), Some(shader)) = (rrect(pr, radius * self.k), shader) {
            let paint = Paint { shader, anti_alias: true, ..Default::default() };
            self.pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
        }
    }

    /// Colour that runs around an outline. The glass under it stays as it was cached.
    /// `phase` is how far the lights have moved, in turns. `rest` is the edge colour, `lit` the accent.
    /// `heat` is the Fire 2012 strip, empty for every other pattern.
    pub fn edge_lights(&mut self, r: Rect, form: Outline, phase: f32, mode: Rgb, width: f32, rest: Color, lit: Color, heat: &[u8]) {
        if mode == Rgb::Off || r.w <= 1.0 || r.h <= 1.0 {
            return;
        }
        let k = self.k;
        let pr = self.px(r);
        let pts = form.scaled(k).polygon(pr, k);
        if pts.len() < 2 {
            return;
        }
        let mut len = vec![0.0f32];
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            len.push(len[i] + (b.0 - a.0).hypot(b.1 - a.1));
        }
        let peri = *len.last().unwrap_or(&0.0);
        if peri < 4.0 {
            return;
        }
        // About a colour every few pixels, and never so many that a long island costs a frame.
        let step = (peri / 56.0).max(4.0 * k).min(10.0 * k);
        let stroke = Stroke { width: (width * k).max(1.0), line_cap: tiny_skia::LineCap::Round, ..Default::default() };
        let at = |d: f32| {
            let d = d.rem_euclid(peri);
            let i = len.partition_point(|x| *x <= d).saturating_sub(1).min(pts.len() - 1);
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            let span = (len[i + 1] - len[i]).max(1e-3);
            let t = ((d - len[i]) / span).clamp(0.0, 1.0);
            (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
        };
        let hue = |turns: f32| Color::from_hsl(turns.rem_euclid(1.0) * 360.0, 0.85, 0.58);
        let stroke_all = |pm: &mut Pixmap, c: Color| {
            if let Some(path) = form.scaled(k).path(pr, k) {
                pm.stroke_path(&path, &paint(c), &stroke, Transform::identity(), None);
            }
        };
        // Patterns that paint the whole rim one colour.
        let whole = match mode {
            Rgb::Cycle => Some(hue(phase)),
            Rgb::Breathe => {
                let wave = 0.5 + 0.5 * (phase * std::f32::consts::TAU).sin();
                Some(rest.mix(lit, wave))
            }
            _ => None,
        };
        if let Some(c) = whole {
            stroke_all(self.pm, c);
            return;
        }
        let spark = |slot: i32, tick: i32| noise(slot as f32 * 0.37 + tick as f32, r.x * 0.02 + tick as f32 * 0.11);
        let tick = (phase * 14.0).floor() as i32;
        // Fire starts at the middle of the bottom edge, everything else where the outline does.
        let from = if mode == Rgb::Fire {
            let far = |d: f32| (at(d).0 - (pr.x + pr.w / 2.0)).abs() + (at(d).1 - pr.bottom()).abs();
            (0..64).map(|n| n as f32 / 64.0 * peri).min_by(|a, b| far(*a).total_cmp(&far(*b))).unwrap_or(0.0)
        } else {
            0.0
        };
        let mut d = 0.0;
        let mut slot = 0i32;
        while d < peri {
            let e = (d + step).min(peri);
            let (x0, y0) = at(d);
            let (x1, y1) = at(e.min(peri - 0.01));
            let along = ((d - from) / peri).rem_euclid(1.0);
            let drift = (d + r.x * k) / peri;
            let c = rim_tone(mode, along, drift, slot, phase, tick, rest, lit, heat, &spark, &hue);
            let mut pb = PathBuilder::new();
            pb.move_to(x0, y0);
            // Through every corner on the way, or a tight curve would be cut short.
            for n in len.partition_point(|x| *x <= d)..len.partition_point(|x| *x < e).min(pts.len()) {
                pb.line_to(pts[n].0, pts[n].1);
            }
            pb.line_to(x1, y1);
            if let Some(path) = pb.finish() {
                self.pm.stroke_path(&path, &paint(c), &stroke, Transform::identity(), None);
            }
            d = e;
            slot += 1;
        }
    }

    pub fn circle(&mut self, cx: f32, cy: f32, r: f32, c: Color) {
        if let Some(p) = PathBuilder::from_circle(cx * self.k, cy * self.k, r * self.k) {
            self.pm.fill_path(&p, &paint(c), FillRule::Winding, Transform::identity(), None);
        }
    }

    /// A ring that fills clockwise from the top, as far as `v` says.
    pub fn ring(&mut self, cx: f32, cy: f32, r: f32, width: f32, v: f32, c: Color, track: Color) {
        let k = self.k;
        let stroke = Stroke { width: width * k, line_cap: tiny_skia::LineCap::Round, ..Default::default() };
        if let Some(p) = PathBuilder::from_circle(cx * k, cy * k, r * k) {
            let mut s = stroke.clone();
            s.line_cap = tiny_skia::LineCap::Butt;
            self.pm.stroke_path(&p, &paint(track), &s, Transform::identity(), None);
        }
        let v = v.clamp(0.0, 1.0);
        if v <= 0.001 {
            return;
        }
        let mut pb = PathBuilder::new();
        let steps = (64.0 * v).ceil().max(2.0) as usize;
        for i in 0..=steps {
            let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * v * i as f32 / steps as f32;
            let (x, y) = ((cx + r * a.cos()) * k, (cy + r * a.sin()) * k);
            if i == 0 {
                pb.move_to(x, y)
            } else {
                pb.line_to(x, y)
            }
        }
        if let Some(p) = pb.finish() {
            self.pm.stroke_path(&p, &paint(c), &stroke, Transform::identity(), None);
        }
    }

    /// A line over the last values, with a fading area under it.
    pub fn chart(&mut self, r: Rect, values: &[f32], width: f32, c: Color) {
        if values.len() < 2 {
            return;
        }
        let k = self.k;
        let n = values.len() - 1;
        let pt = |i: usize, v: f32| ((r.x + r.w * i as f32 / n as f32) * k, (r.y + r.h * (1.0 - v.clamp(0.0, 1.0))) * k);
        let mut line = PathBuilder::new();
        let mut area = PathBuilder::new();
        area.move_to(r.x * k, (r.y + r.h) * k);
        for (i, v) in values.iter().enumerate() {
            let (x, y) = pt(i, *v);
            if i == 0 {
                line.move_to(x, y)
            } else {
                line.line_to(x, y)
            }
            area.line_to(x, y);
        }
        area.line_to((r.x + r.w) * k, (r.y + r.h) * k);
        area.close();
        if let Some(p) = area.finish() {
            let shader = LinearGradient::new(
                Point::from_xy(0.0, r.y * k),
                Point::from_xy(0.0, (r.y + r.h) * k),
                vec![GradientStop::new(0.0, skia(c.alpha(0.35))), GradientStop::new(1.0, skia(c.alpha(0.0)))],
                tiny_skia::SpreadMode::Pad,
                Transform::identity(),
            );
            if let Some(shader) = shader {
                let mut p2 = Paint::default();
                p2.shader = shader;
                p2.anti_alias = true;
                self.pm.fill_path(&p, &p2, FillRule::Winding, Transform::identity(), None);
            }
        }
        if let Some(p) = line.finish() {
            let s = Stroke { width: width * k, line_join: tiny_skia::LineJoin::Round, line_cap: tiny_skia::LineCap::Round, ..Default::default() };
            self.pm.stroke_path(&p, &paint(c), &s, Transform::identity(), None);
        }
    }

    /// Text, vertically centred in `r`, from its left edge; `align` 0.5 centres it.
    pub fn text(&mut self, s: &str, r: Rect, size: f32, weight: u16, c: Color, align: f32) {
        self.text_in(s, r, size, weight, c, align, false)
    }
    /// One symbol from the Nerd Font, centred in `r`.
    pub fn glyph(&mut self, g: char, r: Rect, size: f32, c: Color) {
        self.text_in(&g.to_string(), r, size, 400, c, 0.5, true)
    }

    fn text_in(&mut self, s: &str, r: Rect, size: f32, weight: u16, c: Color, align: f32, glyph: bool) {
        if s.is_empty() || c.a <= 0.0 {
            return;
        }
        let k = self.k;
        let px = (size * k).round();
        let (pw, ph) = (self.pm.width() as i32, self.pm.height() as i32);
        let (w, lh) = self.fonts.size_of(s, px, weight, glyph);
        let ox = ((r.x * k) + ((r.w * k) - w).max(0.0) * align).round() as i32;
        let oy = ((r.y * k) + (r.h * k - lh) / 2.0).round() as i32;
        let clip = ((r.x * k).floor() as i32, ((r.x + r.w) * k).ceil() as i32);
        let col = cosmic_text::Color::rgba((c.r * 255.0) as u8, (c.g * 255.0) as u8, (c.b * 255.0) as u8, (c.a * 255.0) as u8);
        let data = self.pm.data_mut();
        self.fonts.draw(s, px, weight, glyph, col, |x, y, w, h, c| {
            let a = c.a() as f32 / 255.0;
            if a <= 0.0 {
                return;
            }
            for yy in (oy + y).max(0)..(oy + y + h as i32).min(ph) {
                for xx in (ox + x).max(clip.0.max(0))..(ox + x + w as i32).min(pw).min(clip.1) {
                    let i = (yy * pw + xx) as usize * 4;
                    let d = &mut data[i..i + 4];
                    let inv = 1.0 - a;
                    d[0] = (c.r() as f32 * a + d[0] as f32 * inv).round() as u8;
                    d[1] = (c.g() as f32 * a + d[1] as f32 * inv).round() as u8;
                    d[2] = (c.b() as f32 * a + d[2] as f32 * inv).round() as u8;
                    d[3] = (255.0 * a + d[3] as f32 * inv).round() as u8;
                }
            }
        });
    }
}

impl Painter<'_> {
    /// A picture (already at the right size in physical pixels) centred in `r`, scaled around its middle.
    pub fn image(&mut self, img: &Pixmap, r: Rect, scale: f32, alpha: f32) {
        let k = self.k;
        let (w, h) = (img.width() as f32, img.height() as f32);
        let target = r.w.min(r.h) * k * scale;
        let s = target / w.max(h);
        let (cx, cy) = (r.cx() * k, r.cy() * k);
        if (s - 1.0).abs() < 0.01 && alpha >= 1.0 {
            return blit(self.pm, img, (cx - w / 2.0).round() as i32, (cy - h / 2.0).round() as i32);
        }
        let t = Transform::from_row(s, 0.0, 0.0, s, cx - w * s / 2.0, cy - h * s / 2.0);
        let p = tiny_skia::PixmapPaint { opacity: alpha, quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
        self.pm.draw_pixmap(0, 0, img.as_ref(), &p, t, None);
    }

    /// A picture cut to a rounded rectangle, filling `r`.
    pub fn cover(&mut self, img: &Pixmap, r: Rect, radius: f32) {
        let k = self.k;
        let pr = self.px(r);
        let (tw, th) = (pr.w.round().max(1.0) as u32, pr.h.round().max(1.0) as u32);
        let Some(mut tmp) = Pixmap::new(tw, th) else { return };
        let (w, h) = (img.width() as f32, img.height() as f32);
        let s = (tw as f32 / w).max(th as f32 / h);
        let t = Transform::from_row(s, 0.0, 0.0, s, (tw as f32 - w * s) / 2.0, (th as f32 - h * s) / 2.0);
        let p = tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bicubic, ..Default::default() };
        tmp.draw_pixmap(0, 0, img.as_ref(), &p, t, None);
        if let Some(m) = self.cache.mask(tw, th, Outline::from(radius * k), k) {
            tmp.apply_mask(&m);
        }
        blit(self.pm, &tmp, pr.x.round() as i32, pr.y.round() as i32);
    }

    /// An island's own picture, laid where the island is and cut to its outline.
    pub fn cover_at(&mut self, img: &mut Pixmap, r: Rect, form: Outline) {
        let pr = self.px(r);
        if let Some(m) = self.cache.mask(img.width(), img.height(), form.scaled(self.k), self.k) {
            img.apply_mask(&m);
        }
        blit(self.pm, img, pr.x.round() as i32, pr.y.round() as i32);
    }

    /// Glass in any style, kept by size: what changes size every frame is painted every frame.
    pub fn glass_style(&mut self, r: Rect, form: impl Into<Outline>, tint: (Color, Color), rim: Color, hairline: Option<Color>, shadow: f32) {
        self.panel(r, form.into(), tint, rim, hairline, shadow, None)
    }

    /// The same, in a moulding if there is one.
    #[allow(clippy::too_many_arguments)]
    pub fn panel(&mut self, r: Rect, form: Outline, tint: (Color, Color), rim: Color, hairline: Option<Color>, shadow: f32, trim: Option<Trim>) {
        let k = self.k;
        let pr = self.px(r);
        let (x, y) = (pr.x.round(), pr.y.round());
        let style = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            for c in [Some(tint.0), Some(tint.1), Some(rim), hairline] {
                c.map(|c| [c.r, c.g, c.b, c.a].map(f32::to_bits)).hash(&mut h);
            }
            shadow.to_bits().hash(&mut h);
            trim.map(|t| [t.gold.r, t.gold.g, t.gold.b, t.size].map(f32::to_bits)).hash(&mut h);
            h.finish()
        };
        let key = (pr.w.round() as u32, pr.h.round() as u32, form.scaled(k).key(), style);
        let m = (16.0 * k).ceil();
        let img = match self.cache.glass.get(&key) {
            Some(i) => i.clone(),
            None => {
                let Some(mut tmp) = Pixmap::new(key.0 + 2 * m as u32, key.1 + 2 * m as u32) else { return };
                {
                    let mut p = Painter { pm: &mut tmp, k, fonts: &mut *self.fonts, cache: &mut *self.cache };
                    p.glass(rect(m / k, m / k, key.0 as f32 / k, key.1 as f32 / k), form, tint, rim, hairline, shadow, trim);
                }
                let i = std::rc::Rc::new(tmp);
                if self.cache.glass.len() > 400 {
                    self.cache.glass.clear();
                }
                self.cache.glass.insert(key, i.clone());
                i
            }
        };
        blit(self.pm, &img, x as i32 - m as i32, y as i32 - m as i32);
    }
}

/// Pictures that depend only on a size: the glass of an island, the shape that cuts its content.
#[derive(Default)]
pub struct Cache {
    glass: HashMap<(u32, u32, (u8, u32), u64), std::rc::Rc<Pixmap>>,
    masks: HashMap<(u32, u32, (u8, u32)), std::rc::Rc<Mask>>,
}

impl Cache {
    /// The palette or the scale changed: everything has to be painted anew.
    pub fn clear(&mut self) {
        self.glass.clear();
        self.masks.clear();
    }
    fn mask(&mut self, w: u32, h: u32, form: Outline, k: f32) -> Option<std::rc::Rc<Mask>> {
        let key = (w, h, form.key());
        if let Some(m) = self.masks.get(&key) {
            return Some(m.clone());
        }
        let mut m = Mask::new(w, h)?;
        m.fill_path(&form.path(rect(0.0, 0.0, w as f32, h as f32), k)?, FillRule::Winding, true, Transform::identity());
        let m = std::rc::Rc::new(m);
        if self.masks.len() > 400 {
            self.masks.clear();
        }
        self.masks.insert(key, m.clone());
        Some(m)
    }
}

/// `src` over `dst` at a whole-pixel offset; both premultiplied. Plain integer work the compiler
/// vectorises, far quicker than a general transformed draw for what only needs copying.
pub fn blit(dst: &mut Pixmap, src: &Pixmap, x: i32, y: i32) {
    let (dw, dh) = (dst.width() as i32, dst.height() as i32);
    let (sw, sh) = (src.width() as i32, src.height() as i32);
    let (x0, x1) = (x.max(0), (x + sw).min(dw));
    if x0 >= x1 {
        return;
    }
    let s = src.data();
    let d = dst.data_mut();
    for row in y.max(0)..(y + sh).min(dh) {
        let sy = row - y;
        let so = ((sy * sw + (x0 - x)) * 4) as usize;
        let doff = ((row * dw + x0) * 4) as usize;
        let n = ((x1 - x0) * 4) as usize;
        let (sr, dr) = (&s[so..so + n], &mut d[doff..doff + n]);
        for (dp, sp) in dr.chunks_exact_mut(4).zip(sr.chunks_exact(4)) {
            let a = sp[3] as u32;
            if a == 0 {
                continue;
            }
            let inv = 255 - a;
            for c in 0..4 {
                dp[c] = (sp[c] as u32 + (dp[c] as u32 * inv + 127) / 255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fire_burns_at_the_start_dies_down_and_flickers() {
        let mut h = vec![0u8; 40];
        (0..90).for_each(|n| step_fire(&mut h, n * 31));
        let (mut low, mut high, mut moved) = (0u64, 0u64, 0u64);
        for n in 90..690 {
            let before = h.clone();
            step_fire(&mut h, n * 31);
            low += h[..8].iter().map(|v| *v as u64).sum::<u64>();
            high += h[32..].iter().map(|v| *v as u64).sum::<u64>();
            moved += h.iter().zip(&before).map(|(a, b)| a.abs_diff(*b) as u64).sum::<u64>();
        }
        let (low, high, moved) = (low / 4800, high / 4800, moved / 24000);
        assert!(low > 110 && high < 70, "{low} at the start, {high} at the end");
        assert!(moved >= 8, "a cell changes by {moved} a step");
    }
}
