//! Crown moulding around a panel: a gold bead, a walnut cove and a second bead, carved along
//! whatever outline the panel has and lit from above. Nothing here is a picture; each pixel is shaded
//! by how far it is from the edge, so it fits any size and shape.

use crate::outline::Outline;
use smooth_core::color::{rgb, Color};
use smooth_core::Rect;
use tiny_skia::Pixmap;

/// How wide it is, in bar units at size 1.
pub const WIDTH: f32 = 7.0;
/// How much of that lies outside what the bubble would be without it, so its content keeps its room.
pub const OUTSIDE: f32 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trim {
    pub gold: Color,
    /// A fraction of the full width, for what is smaller or has less room to spare.
    pub size: f32,
}

const WOOD: Color = rgb(0x7a4322);
const DARK: Color = rgb(0x140805);

type V = (f32, f32, f32);
const LIGHT: V = (-0.30, -0.78, 0.55);

fn scale(c: Color, k: f32) -> Color {
    Color { r: (c.r * k).min(1.0), g: (c.g * k).min(1.0), b: (c.b * k).min(1.0), a: c.a }
}
fn lit(n: V) -> f32 {
    (n.0 * LIGHT.0 + n.1 * LIGHT.1 + n.2 * LIGHT.2).clamp(0.0, 1.0)
}
fn metal(gold: Color, l: f32) -> Color {
    if l < 0.55 {
        scale(gold, 0.42).mix(gold, l / 0.55)
    } else {
        gold.mix(rgb(0xfff6d8), ((l - 0.55) / 0.45).powf(1.6) * 0.85)
    }
}

/// Smooth noise over a grid, 0 – 1, always the same.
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

/// `d` into the panel from its edge (0 – 1 across the moulding), where `out` points at the edge and
/// `along` is how far along it this is.
fn shade(d: f32, out: (f32, f32), along: f32, gold: Color, panel: Color) -> Color {
    let bead = |from: f32, to: f32| {
        let t = ((d - from) / (to - from) * 2.0 - 1.0).clamp(-1.0, 1.0);
        metal(gold, lit((-t * out.0, -t * out.1, (1.0 - t * t).sqrt())))
    };
    match d {
        d if d < 0.09 => DARK,
        d if d < 0.30 => bead(0.09, 0.30),
        d if d < 0.33 => DARK,
        d if d < 0.75 => {
            // A hollow falling towards the panel: steep at the outside, nearly flat where it ends.
            let t = (d - 0.33) / 0.42;
            let a = (72.0 - 60.0 * t).to_radians();
            let l = lit((-out.0 * a.sin(), -out.1 * a.sin(), a.cos()));
            let grain = 0.72 + 0.36 * noise(along * 0.11, d * 9.0) + 0.2 * noise(along * 0.5 + 40.0, d * 24.0);
            scale(WOOD, (0.78 + 1.05 * l) * grain)
        }
        d if d < 0.78 => DARK,
        d if d < 0.97 => bead(0.78, 0.97),
        d if d < 1.5 => {
            // What the moulding throws on the panel, most of it from the top.
            let s = 1.0 - (d - 0.97) / 0.53;
            let a = s * s * (0.42 + 0.25 * (-out.1).max(0.0));
            let all = a + panel.a * (1.0 - a);
            Color { a: all, ..panel.mix(Color::BLACK, a / all.max(1e-3)) }
        }
        _ => panel,
    }
}

/// The panel and its moulding over whatever `pm` holds there. All in pixels; `k` of them make a bar unit.
pub fn carve(pm: &mut Pixmap, r: Rect, form: Outline, tint: (Color, Color), trim: Trim, k: f32) {
    let edge = form.polygon(r, k);
    let (w, h) = (pm.width() as i32, pm.height() as i32);
    let wide = (WIDTH * trim.size * k).max(1.0);
    // Between the ends every column is the same but for the grain, so its distances are worked out once.
    let cap = (form.c.min(r.w / 2.0) + wide * 1.5 + 3.0 * k).ceil();
    let (from, to) = ((r.x + cap) as i32, (r.right() - cap) as i32);
    let (x0, x1) = ((r.x.floor() as i32 - 1).max(0), (r.right().ceil() as i32 + 1).min(w));
    for y in (r.y.floor() as i32 - 1).max(0)..(r.bottom().ceil() as i32 + 1).min(h) {
        let py = y as f32 + 0.5;
        let t = ((py - r.y) / r.h).clamp(0.0, 1.0);
        let panel = Color { a: tint.0.a + (tint.1.a - tint.0.a) * t, ..tint.0.mix(tint.1, t) };
        let mut middle = None;
        for x in x0..x1 {
            let px = x as f32 + 0.5;
            let (d, out) = if x > from && x < to { *middle.get_or_insert_with(|| reach(&edge, px, py)) } else { reach(&edge, px, py) };
            let cover = (d + 0.5).clamp(0.0, 1.0);
            if cover <= 0.0 {
                continue;
            }
            let along = if out.1.abs() >= out.0.abs() { px } else { py + 1000.0 } / k;
            // Three looks at each pixel keep the lines between gold and wood from stepping.
            let mut sum = [0.0f32; 4];
            let looks: &[f32] = if d > wide * 1.6 { &[0.0] } else { &[-0.33, 0.0, 0.33] };
            for o in looks {
                let c = shade((d + o).max(0.0) / wide, out, along, trim.gold, panel);
                for (s, v) in sum.iter_mut().zip([c.r * c.a, c.g * c.a, c.b * c.a, c.a]) {
                    *s += v / looks.len() as f32;
                }
            }
            let at = ((y * w + x) * 4) as usize;
            let under = &mut pm.data_mut()[at..at + 4];
            for (u, s) in under.iter_mut().zip(sum) {
                // The panel takes the place of the shadow under it instead of lying over it.
                *u = (*u as f32 * (1.0 - cover) + s * 255.0 * cover).round().clamp(0.0, 255.0) as u8;
            }
            let a = under[3];
            under[..3].iter_mut().for_each(|c| *c = (*c).min(a));
        }
    }
}

/// How far inside an outline a point is (negative outside), and which way its nearest edge lies.
fn reach(edge: &[(f32, f32)], x: f32, y: f32) -> (f32, (f32, f32)) {
    let (mut best, mut near, mut inside) = (f32::MAX, (0.0, 0.0), false);
    for (n, &(ax, ay)) in edge.iter().enumerate() {
        let (bx, by) = edge[(n + 1) % edge.len()];
        let (dx, dy) = (bx - ax, by - ay);
        let t = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy).max(1e-9)).clamp(0.0, 1.0);
        let (ex, ey) = (ax + dx * t - x, ay + dy * t - y);
        let q = ex * ex + ey * ey;
        if q < best {
            best = q;
            near = (ex, ey);
        }
        if (ay <= y) != (by <= y) && x < ax + dx * (y - ay) / dy {
            inside = !inside;
        }
    }
    let d = best.sqrt();
    let s = if inside { 1.0 } else { -1.0 };
    (s * d, if d > 1e-4 { (near.0 / d * s, near.1 / d * s) } else { (0.0, -1.0) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_core::config::Form;
    use smooth_core::rect;

    #[test]
    fn it_follows_every_form_and_leaves_the_middle_alone() {
        let red = rgb(0x5a0f14).alpha(0.8);
        for f in Form::ALL {
            let mut pm = Pixmap::new(440, 132).unwrap();
            let r = rect(20.0, 20.0, 400.0, 92.0);
            carve(&mut pm, r, Outline::new(*f, 0.6, 92.0, 2.0), (red, red), Trim { gold: rgb(0xc8963e), size: 1.0 }, 2.0);
            let at = |x: u32, y: u32| pm.pixel(x, y).unwrap();
            assert_eq!(at(4, 4).alpha(), 0, "{f:?}");
            let mid = at(220, 66);
            assert!((mid.alpha() as i32 - 204).abs() <= 1 && mid.red() > mid.green() * 3, "{f:?} {mid:?}");
            // Opaque gold near the top edge, brighter than the same bead's shaded side.
            let bead = (20..26).map(|y| at(220, y)).max_by_key(|p| p.red()).unwrap();
            assert!(bead.alpha() == 255 && bead.red() > 180 && bead.green() > bead.blue(), "{f:?} {bead:?}");
        }
    }
}
