//! A theme of one's own: four colours, and everything else on the bar worked out from them.

use crate::trim::{self, Trim};
use smooth_core::color::{rgb, Color, Palette};
use smooth_core::config::{Colours, Config, Theme, Trim as Kind};

/// What can be given a colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Bubble,
    Text,
    Accent,
    Edge,
}

impl Part {
    pub const ALL: [Part; 4] = [Part::Bubble, Part::Text, Part::Accent, Part::Edge];
    pub fn name(self) -> &'static str {
        match self {
            Part::Bubble => "Bubbles",
            Part::Text => "Text",
            Part::Accent => "Accent",
            Part::Edge => "Edges",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Part::Bubble => "bubble",
            Part::Text => "text",
            Part::Accent => "accent",
            Part::Edge => "edge",
        }
    }
    pub fn of(self, c: &Colours) -> &String {
        match self {
            Part::Bubble => &c.bubble,
            Part::Text => &c.text,
            Part::Accent => &c.accent,
            Part::Edge => &c.edge,
        }
    }
    pub fn of_mut(self, c: &mut Colours) -> &mut String {
        match self {
            Part::Bubble => &mut c.bubble,
            Part::Text => &mut c.text,
            Part::Accent => &mut c.accent,
            Part::Edge => &mut c.edge,
        }
    }
    /// The colour it has now: the one that was chosen, or what was worked out.
    pub fn now(self, c: &Colours, p: &Palette) -> Color {
        if let Some(c) = Color::parse(self.of(c)) {
            return c;
        }
        match self {
            Part::Bubble => p.solid,
            Part::Text => p.text,
            Part::Accent => p.accent,
            Part::Edge => p.solid.mix(p.rim.alpha(1.0), p.rim.a),
        }
    }
}

/// Well-known ones to start from: bubbles, text, accent, edges.
const READY: [(&str, [u32; 4]); 7] = [
    ("Nord", [0x2e3440, 0xeceff4, 0x88c0d0, 0x4c566a]),
    ("Dracula", [0x282a36, 0xf8f8f2, 0xbd93f9, 0x6272a4]),
    ("Catppuccin", [0x1e1e2e, 0xcdd6f4, 0xcba6f7, 0x585b70]),
    ("Gruvbox", [0x282828, 0xebdbb2, 0xfe8019, 0x665c54]),
    ("Tokyo Night", [0x1a1b26, 0xc0caf5, 0x7aa2f7, 0x3b4261]),
    ("Rosé Pine", [0x191724, 0xe0def4, 0xebbcba, 0x524f67]),
    ("Solarized Light", [0xfdf6e3, 0x073642, 0x268bd2, 0x93a1a1]),
];

pub fn ready() -> Vec<(&'static str, Colours)> {
    let four = |[b, t, a, e]: [u32; 4]| Colours { bubble: rgb(b).hex(), text: rgb(t).hex(), accent: rgb(a).hex(), edge: rgb(e).hex(), ..Default::default() };
    // Crimson panels in gold and walnut.
    let hall = Colours { trim: Kind::Moulding, ..four([0x6a1014, 0xf7e7c3, 0xffc640, 0xd09a3a]) };
    std::iter::once(("Guild Hall", hall)).chain(READY.iter().map(|(n, c)| (*n, four(*c)))).collect()
}

/// The moulding around something `size` times its usual size, if the theme has one.
pub fn trim(cfg: &Config, size: f32) -> Option<Trim> {
    let c = &cfg.look.colours;
    (cfg.look.theme == Theme::Custom && c.trim == Kind::Moulding).then(|| Trim { gold: Color::parse(&c.edge).unwrap_or(rgb(0xd09a3a)), size })
}

/// What a moulding adds to an island above and below, in the island's own units.
pub fn frame(cfg: &Config) -> f32 {
    trim(cfg, 1.0).map_or(0.0, |_| trim::OUTSIDE)
}

/// A name as it is typed: `rose-pine`, `Rosé Pine`.
pub fn key(s: &str) -> String {
    s.to_lowercase().replace('é', "e").replace([' ', '-', '_'], "")
}

/// `plain` is what the bar would look like without a theme; whatever was not chosen stays as it is there.
pub fn palette(c: &Colours, plain: Palette, tint: f32) -> Palette {
    let get = |p: Part| Color::parse(p.of(c));
    let mut p = plain;
    if let Some(b) = get(Part::Bubble) {
        // Dark or light by what can be read on it.
        let dark = b.contrast(Color::WHITE) >= b.contrast(rgb(0x16161a));
        let accent = plain.accent;
        p = Palette::new(dark, accent, tint);
        p.tint = (b.alpha(p.tint.0.a), b.mix(Color::BLACK, if dark { 0.14 } else { 0.05 }).alpha(p.tint.1.a));
        p.solid = b;
    }
    if c.trim == Kind::Moulding {
        // A carved frame wants a panel in it rather than a pane of glass, and a deeper foot.
        let a = (0.55 + 0.45 * tint).min(0.97);
        p.tint = (p.tint.0.alpha(a), p.tint.0.mix(Color::BLACK, if p.dark { 0.48 } else { 0.1 }).alpha(a));
    }
    if let Some(t) = get(Part::Text) {
        p.text = t;
        p.dim = t.alpha(0.7);
        p.faint = t.alpha(0.46);
        p.track = t.alpha(0.13);
        p.line = t.alpha(0.1);
        p.glow = t.alpha(0.065);
    }
    // Exactly the colour that was picked, unlike the one from Plasma, which is made to fit.
    if let Some(a) = get(Part::Accent) {
        p.accent = a;
        p.on_accent = if a.contrast(rgb(0x101014)) >= a.contrast(Color::WHITE) { rgb(0x101014) } else { Color::WHITE };
    }
    if let Some(e) = get(Part::Edge) {
        p.rim = e.alpha(0.9);
    }
    p
}

/// For menus: the theme, unless its text cannot be read on it. There has to be a way back from that.
pub fn readable(p: Palette) -> Palette {
    if p.text.contrast(p.solid) >= 2.5 {
        return p;
    }
    let dark = p.solid.contrast(Color::WHITE) >= p.solid.contrast(rgb(0x16161a));
    let q = Palette::new(dark, p.accent, 0.9);
    Palette { tint: p.tint, solid: p.solid, rim: p.rim, accent: p.accent, on_accent: p.on_accent, ..q }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain() -> Palette {
        Palette::new(true, rgb(0x7c8cff), 0.6)
    }

    #[test]
    fn a_theme_without_colours_changes_nothing() {
        assert_eq!(palette(&Colours::default(), plain(), 0.6), plain());
    }
    #[test]
    fn the_ready_ones_can_be_read() {
        for (n, c) in ready() {
            let p = palette(&c, plain(), 0.6);
            assert!(Part::ALL.iter().all(|x| x.now(&c, &p).hex() == *x.of(&c)), "{n}");
            assert!(p.text.contrast(p.solid) >= 7.0, "{n}");
            assert!(p.accent.contrast(p.solid) >= 3.0 && p.on_accent.contrast(p.accent) >= 3.0, "{n}: {} {}", p.accent.contrast(p.solid), p.on_accent.contrast(p.accent));
            assert_eq!(readable(p), p);
        }
    }
    #[test]
    fn text_follows_the_bubbles_until_it_is_chosen() {
        let c = |b: &str, t: &str| palette(&Colours { bubble: b.into(), text: t.into(), ..Default::default() }, plain(), 0.6);
        assert!(c("#ffe08a", "").text.luminance() < 0.1 && c("#301040", "").text.luminance() > 0.8);
        let same = c("#ffffff", "#fefefe");
        assert!(same.text.contrast(same.solid) < 1.1 && readable(same).text.contrast(same.solid) > 7.0);
    }
}
