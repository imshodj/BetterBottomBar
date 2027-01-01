//! The outline of a bubble: what its glass, its blur and the edge that cuts its content all follow.

use smooth_core::config::{Config, Form};
use smooth_core::{rect, Rect};
use tiny_skia::{Path, PathBuilder};

/// A form and how much of it there is at each corner: a radius, or what is cut away.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outline {
    pub form: Form,
    pub c: f32,
}

/// A plain number is a rounded rectangle with that radius.
impl From<f32> for Outline {
    fn from(c: f32) -> Self {
        Outline { form: Form::Rounded, c }
    }
}

/// Corners that are not the point of a form are still taken off a little, so nothing looks sharp by accident.
const SOFT: f32 = 2.5;

/// Whether the size of its corners is up to the user.
pub fn has_corner(f: Form) -> bool {
    matches!(f, Form::Rounded | Form::Cut | Form::Leaf | Form::Ticket | Form::Tab)
}

pub fn form_of(cfg: &Config, key: &str) -> Form {
    cfg.bar.shapes.get(key).copied().unwrap_or(cfg.bar.shape)
}

impl Outline {
    /// Of something `h` tall, all in the same unit. `unit` is how many of them a bar unit takes.
    pub fn new(form: Form, corner: f32, h: f32, unit: f32) -> Self {
        let c = match form {
            Form::Pill => (h / 2.0).min(24.0 * unit),
            Form::Square => 0.0,
            Form::Hexagon => h * 0.34,
            Form::Slanted => h * 0.3,
            // Only some of their corners are round, so these can use the whole height.
            Form::Leaf | Form::Tab => h * 0.9 * corner,
            // Bites that met in the middle would leave only spikes.
            Form::Ticket => h * 0.4 * corner,
            _ => h / 2.0 * corner,
        };
        Outline { form, c }
    }
    pub fn scaled(self, k: f32) -> Self {
        Outline { c: self.c * k, ..self }
    }
    /// The same outline `d` further out, as a shadow or a rim wants it.
    pub fn grown(self, d: f32) -> Self {
        match self.form {
            Form::Pill | Form::Rounded | Form::Leaf | Form::Tab => Outline { c: (self.c + d).max(0.0), ..self },
            _ => self,
        }
    }
    /// The same form for something smaller that lies in it, such as the glow of a button.
    pub fn inner(self, from: f32, to: f32) -> Self {
        self.scaled(to / from.max(1.0))
    }
    pub fn key(self) -> (u8, u32) {
        (self.form as u8, self.c.to_bits())
    }
    /// How far a slanted one leans into its neighbour's room, if that leans the same way.
    pub fn lean(self) -> f32 {
        if self.form == Form::Slanted {
            self.c
        } else {
            0.0
        }
    }

    pub fn path(self, r: Rect, k: f32) -> Option<Path> {
        if r.w <= 0.0 || r.h <= 0.0 {
            return None;
        }
        if self.round() {
            return crate::paint::rrect(r, self.c);
        }
        let mut pb = PathBuilder::new();
        for (n, (x, y)) in self.points(r, k).into_iter().enumerate() {
            if n == 0 {
                pb.move_to(x, y);
            } else {
                pb.line_to(x, y);
            }
        }
        pb.close();
        pb.finish()
    }

    /// As `path` has it, in points.
    pub fn polygon(self, r: Rect, k: f32) -> Vec<(f32, f32)> {
        self.points(r, k)
    }

    fn round(self) -> bool {
        matches!(self.form, Form::Pill | Form::Rounded | Form::Square)
    }

    /// Clockwise from the top left. `k` is how many pixels a bar unit takes.
    fn points(self, r: Rect, k: f32) -> Vec<(f32, f32)> {
        let most = if matches!(self.form, Form::Leaf | Form::Tab) { r.h } else { r.h / 2.0 };
        let c = self.c.min(r.w / 2.0).min(most).max(0.0);
        let (x0, y0, x1, y1) = (r.x, r.y, r.x + r.w, r.y + r.h);
        let s = SOFT * k;
        match self.form {
            Form::Cut => soften(&[(x0 + c, y0, s), (x1 - c, y0, s), (x1, y0 + c, s), (x1, y1 - c, s), (x1 - c, y1, s), (x0 + c, y1, s), (x0, y1 - c, s), (x0, y0 + c, s)]),
            Form::Hexagon => {
                let m = (y0 + y1) / 2.0;
                soften(&[(x0 + c, y0, s), (x1 - c, y0, s), (x1, m, s), (x1 - c, y1, s), (x0 + c, y1, s), (x0, m, s)])
            }
            Form::Slanted => soften(&[(x0 + c, y0, s * 1.6), (x1, y0, s * 1.6), (x1 - c, y1, s * 1.6), (x0, y1, s * 1.6)]),
            Form::Leaf => soften(&[(x0, y0, c), (x1, y0, s), (x1, y1, c), (x0, y1, s)]),
            Form::Tab => soften(&[(x0, y0, c), (x1, y0, c), (x1, y1, s), (x0, y1, s)]),
            Form::Ticket => {
                // A quarter circle around each corner, bitten out of it.
                let mut v = vec![];
                for (x, y, from) in [(x0, y0, 90.0f32), (x1, y0, 180.0), (x1, y1, 270.0), (x0, y1, 0.0)] {
                    for n in 0..=16 {
                        let a = (from - 90.0 * n as f32 / 16.0).to_radians();
                        v.push((x + c * a.cos(), y + c * a.sin()));
                    }
                }
                v
            }
            Form::Pill | Form::Rounded | Form::Square => soften(&[(x0, y0, c), (x1, y0, c), (x1, y1, c), (x0, y1, c)]),
        }
    }

    /// Where row `n` of `h` begins and ends within a width of `w`, in pixels.
    pub fn rows(self, w: f32, h: f32, k: f32) -> Vec<(f32, f32)> {
        let p = self.points(rect(0.0, 0.0, w, h), k);
        (0..h.round().max(0.0) as i32)
            .map(|n| {
                let y = n as f32 + 0.5;
                let (mut a, mut b) = (w, 0.0f32);
                for (i, &(ax, ay)) in p.iter().enumerate() {
                    let (bx, by) = p[(i + 1) % p.len()];
                    if (ay <= y) != (by <= y) {
                        let x = ax + (bx - ax) * (y - ay) / (by - ay);
                        a = a.min(x);
                        b = b.max(x);
                    }
                }
                (a, b.max(a))
            })
            .collect()
    }

    /// Room at each end beyond what the content keeps from a pill's, in bar units, for an island
    /// `h` tall: enough for the tallest thing in it, such as a cover, to stay off the edge.
    pub fn pad(self, h: f32) -> f32 {
        if self.round() {
            return 0.0;
        }
        let rows = self.rows(400.0, h, 1.0);
        let edge = (h * 0.175).round() as usize;
        let most = rows[edge..rows.len() - edge].iter().map(|(a, b)| a.max(400.0 - b)).fold(0.0, f32::max);
        (most - h * 0.14).max(0.0).ceil()
    }
}

/// A polygon with each corner rounded by its own radius, as a fine polyline.
fn soften(p: &[(f32, f32, f32)]) -> Vec<(f32, f32)> {
    let n = p.len();
    let mut out = vec![];
    for i in 0..n {
        let (a, v, b) = (p[(i + n - 1) % n], p[i], p[(i + 1) % n]);
        let to = |q: (f32, f32, f32)| {
            let (dx, dy) = (q.0 - v.0, q.1 - v.1);
            let l = dx.hypot(dy);
            (dx / l.max(1e-6), dy / l.max(1e-6), l)
        };
        let (ua, ub) = (to(a), to(b));
        // How far the outline turns here.
        let turn = std::f32::consts::PI - (ua.0 * ub.0 + ua.1 * ub.1).clamp(-1.0, 1.0).acos();
        let half = (turn / 2.0).tan();
        // Two corners share the side between them.
        let share = |l: f32, other: f32| if v.2 + other > 0.0 { l * v.2 / (v.2 + other) } else { 0.0 };
        let t = (v.2 * half).min(share(ua.2, a.2)).min(share(ub.2, b.2));
        if t < 0.05 || half < 1e-3 {
            out.push((v.0, v.1));
            continue;
        }
        let handle = (4.0 / 3.0) * (turn / 4.0).tan() * t / half;
        let at = |u: (f32, f32, f32), d: f32| (v.0 + u.0 * d, v.1 + u.1 * d);
        let (p0, p1, p2, p3) = (at(ua, t), at(ua, t - handle), at(ub, t - handle), at(ub, t));
        let steps = (t.sqrt() * 3.0).ceil().clamp(4.0, 32.0) as i32;
        for s in 0..=steps {
            let s = s as f32 / steps as f32;
            let m = 1.0 - s;
            let f = |a: f32, b: f32, c: f32, d: f32| m * m * m * a + 3.0 * m * m * s * b + 3.0 * m * s * s * c + s * s * s * d;
            out.push((f(p0.0, p1.0, p2.0, p3.0), f(p0.1, p1.1, p2.1, p3.1)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_form_stays_in_its_rectangle_at_any_size() {
        for f in Form::ALL {
            for corner in [0.1, 0.6, 1.0] {
                for (w, h) in [(200.0, 40.0), (46.0, 46.0), (12.0, 40.0), (3.0, 20.0)] {
                    let o = Outline::new(*f, corner, h, 1.0);
                    assert!(o.path(rect(0.0, 0.0, w, h), 1.0).is_some(), "{f:?} {w}x{h}");
                    for (x, y) in o.points(rect(0.0, 0.0, w, h), 1.0) {
                        assert!(x.is_finite() && y.is_finite() && x > -0.01 && y > -0.01 && x < w + 0.01 && y < h + 0.01, "{f:?} {corner} {w}x{h}: {x} {y}");
                    }
                    for (a, b) in o.rows(w, h, 1.0) {
                        assert!(a >= -0.01 && b <= w + 0.01 && a <= b, "{f:?} {w}x{h}: {a} {b}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_blur_follows_the_form() {
        let rows = |f, c| Outline::new(f, c, 40.0, 1.0).rows(200.0, 40.0, 1.0);
        let hex = rows(Form::Hexagon, 0.6);
        assert!(hex[0].0 > 10.0 && hex[20].0 < 2.0 && hex[39].0 > 10.0 && hex[20].1 > 198.0);
        let slant = rows(Form::Slanted, 0.6);
        assert!(slant[2].0 > slant[37].0 + 8.0 && slant[2].1 > slant[37].1 + 8.0);
        let tab = rows(Form::Tab, 1.0);
        assert!(tab[0].0 > 12.0 && tab[39].0 < 3.0);
        let scoop = rows(Form::Ticket, 0.5);
        assert!(scoop[0].0 > 6.0 && scoop[20].0 < 0.01);
    }

    #[test]
    fn round_ones_need_no_more_room_and_pointed_ones_do() {
        for h in [40.0, 46.0] {
            assert_eq!(Outline::new(Form::Pill, 0.6, h, 1.0).pad(h), 0.0);
            assert!(Outline::new(Form::Hexagon, 0.6, h, 1.0).pad(h) > 0.0);
            assert!(Outline::new(Form::Cut, 1.0, h, 1.0).pad(h) < h / 2.0);
        }
    }
}
