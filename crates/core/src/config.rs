//! Settings. One TOML file; anything missing or wrong falls back to its default.
use crate::color::Color;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

macro_rules! choice {
    ($(#[$m:meta])* $n:ident { $($v:ident),+ }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "kebab-case")]
        pub enum $n { #[default] $($v),+ }
        impl $n { pub const ALL: &'static [$n] = &[$($n::$v),+]; }
    };
}

choice!(
    /// Islands side by side, or one shelf of apps that magnify under the pointer.
    BarStyle { Islands, Dock }
);
choice!(
    /// The outline of an island.
    Form { Pill, Rounded, Square, Cut, Hexagon, Slanted, Leaf, Ticket, Tab }
);
choice!(
    /// What goes around a bubble of the custom theme: a thin line, or carved gold and wood.
    Trim { Thin, Moulding }
);
choice!(Theme { Dark, Light, Auto, Custom });
choice!(
    /// Lights that run around each island's edge. Off leaves the theme's own edge colour.
    Rgb { Off, Flow, Chase, Cycle, Rainbow, Breathe, Sparkle, Gradient, Pulse, Theater, Scanner, Meteor, Comet, Sinelon, Ripple, Bpm, Fire }
);
impl Rgb {
    pub fn name(self) -> &'static str {
        match self {
            Rgb::Off => "Off",
            Rgb::Flow => "Flow",
            Rgb::Chase => "Chase",
            Rgb::Cycle => "Cycle",
            Rgb::Rainbow => "Rainbow",
            Rgb::Breathe => "Breathe",
            Rgb::Sparkle => "Sparkle",
            Rgb::Gradient => "Gradient",
            Rgb::Pulse => "Pulse",
            Rgb::Theater => "Theater",
            Rgb::Scanner => "Larson",
            Rgb::Meteor => "Meteor",
            Rgb::Comet => "Comet",
            Rgb::Sinelon => "Sinelon",
            Rgb::Ripple => "Ripple",
            Rgb::Bpm => "BPM",
            Rgb::Fire => "Fire 2012",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Rgb::Off => "off",
            Rgb::Flow => "flow",
            Rgb::Chase => "chase",
            Rgb::Cycle => "cycle",
            Rgb::Rainbow => "rainbow",
            Rgb::Breathe => "breathe",
            Rgb::Sparkle => "sparkle",
            Rgb::Gradient => "gradient",
            Rgb::Pulse => "pulse",
            Rgb::Theater => "theater",
            Rgb::Scanner => "scanner",
            Rgb::Meteor => "meteor",
            Rgb::Comet => "comet",
            Rgb::Sinelon => "sinelon",
            Rgb::Ripple => "ripple",
            Rgb::Bpm => "bpm",
            Rgb::Fire => "fire",
        }
    }
}
choice!(MotionStyle { Springy, Calm });
choice!(MotionSpeed { Normal, Relaxed, Snappy });
choice!(Clock { Auto, H24, H12 });
choice!(Size { Normal, Small, Large, Larger });

impl Size {
    pub fn factor(self) -> f32 {
        match self {
            Size::Small => 0.88,
            Size::Normal => 1.0,
            Size::Large => 1.14,
            Size::Larger => 1.3,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Island {
    Status,
    Pill,
    Apps,
    Memory,
    Cpu,
    Disk,
    Network,
    /// A plugin's, by the name it has in `bar.order`: `plugin:` and its id.
    Plugin(&'static str),
}

/// What a plugin's island is called in the config.
pub const PLUGIN: &str = "plugin:";

impl Serialize for Island {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.key())
    }
}
impl<'de> Deserialize<'de> for Island {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Island::from_key(&s).ok_or_else(|| serde::de::Error::custom(format!("no island {s:?}")))
    }
}

/// The islands there are; one this version has no name for does not cost the others their places.
fn known<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Island>, D::Error> {
    Ok(Vec::<String>::deserialize(d)?.iter().filter_map(|s| Island::from_key(s)).collect())
}

impl Island {
    pub fn plugin(id: &str) -> Island {
        // Kept for good, once each: there are only ever as many as plugins were installed.
        static NAMES: std::sync::Mutex<std::collections::BTreeSet<&'static str>> = std::sync::Mutex::new(std::collections::BTreeSet::new());
        let key = format!("{PLUGIN}{id}");
        let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = names.get(key.as_str()) {
            return Island::Plugin(n);
        }
        let n: &'static str = Box::leak(key.into_boxed_str());
        names.insert(n);
        Island::Plugin(n)
    }
    /// The plugin whose island this is.
    pub fn plugin_id(self) -> Option<&'static str> {
        match self {
            Island::Plugin(k) => k.strip_prefix(PLUGIN),
            _ => None,
        }
    }
    pub fn from_key(s: &str) -> Option<Island> {
        match s.strip_prefix(PLUGIN) {
            Some(id) => (!id.is_empty()).then(|| Island::plugin(id)),
            None => Island::ALL.iter().copied().find(|i| i.key() == s),
        }
    }
    /// The name it has in `bar.sizes`.
    pub fn key(self) -> &'static str {
        match self {
            Island::Status => "status",
            Island::Pill => "pill",
            Island::Apps => "apps",
            Island::Memory => "memory",
            Island::Cpu => "cpu",
            Island::Disk => "disk",
            Island::Network => "network",
            Island::Plugin(k) => k,
        }
    }
    pub const ALL: &'static [Island] = &[Island::Status, Island::Pill, Island::Apps, Island::Memory, Island::Cpu, Island::Disk, Island::Network];
    /// The pill and the apps are the bar itself; the rest can be switched off.
    pub fn fixed(self) -> bool {
        matches!(self, Island::Pill | Island::Apps | Island::Status)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub general: General,
    pub look: Look,
    pub bar: Bar,
    pub dock: Dock,
    pub plugins: Plugins,
}

/// The shelf of `BarStyle::Dock`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dock {
    /// Icon size at rest, 24 – 128.
    pub tile: u32,
    /// Icon size right under the pointer, 24 – 160.
    pub magnified: u32,
    pub magnification: bool,
    /// Icons bounce while what they start is on its way.
    pub bounce: bool,
    /// Folders after the separator, opened with a click.
    pub folders: Vec<String>,
    pub trash: bool,
}
impl Default for Dock {
    fn default() -> Self {
        Self { tile: 56, magnified: 100, magnification: true, bounce: true, folders: vec![], trash: true }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    pub name: String,
    pub size: Size,
    pub clock: Clock,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub theme: Theme,
    /// 0.3 (clear) – 0.95 (nearly solid).
    pub tint: f32,
    /// `#rrggbb`; empty follows Plasma.
    pub accent: String,
    pub font: String,
    pub style: MotionStyle,
    pub speed: MotionSpeed,
    /// Everything on the bar at once, 0.5 – 2.5, on top of `general.size`.
    pub scale: f32,
    /// Colour running around each island's edge. Off unless asked.
    pub edge_lights: Rgb,
    /// How fast those lights move, 0.25 – 3. The usual is 1.
    pub edge_speed: f32,
    /// Those of `Theme::Custom`, and the last ones put together by hand, to come back to.
    pub colours: Colours,
    pub mine: Colours,
}

/// Colours of one's own, each `#rrggbb`; an empty one follows the desktop.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Colours {
    pub bubble: String,
    pub text: String,
    pub accent: String,
    pub edge: String,
    pub trim: Trim,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bar {
    pub style: BarStyle,
    /// Space between the islands, 0 – 64.
    pub gap: f32,
    /// Each island's own size, by name (`cpu`, `pill`, …), 0.5 – 2.5; missing ones are 1.
    /// Older files keep one number for both; `heights` and `lengths` take over when they are set.
    pub sizes: BTreeMap<String, f32>,
    /// Each island's height, by name, 0.5 – 2.5; missing ones follow `sizes`, then 1.
    pub heights: BTreeMap<String, f32>,
    /// Each island's length, by name, 0.5 – 2.5; missing ones follow `sizes`, then 1.
    pub lengths: BTreeMap<String, f32>,
    /// The outline of every island, and of those that have their own, by name.
    pub shape: Form,
    pub shapes: BTreeMap<String, Form>,
    /// How much of a corner is rounded or cut away, where the shape leaves that open: 0.1 – 1, of half the height.
    pub corner: f32,
    #[serde(deserialize_with = "known")]
    pub order: Vec<Island>,
    pub all_screens: bool,
    /// Only on these, by connector (`DP-1`). Empty leaves it to `all_screens`.
    pub screens: Vec<String>,
    pub reserve_space: bool,
    pub magnify: bool,
    /// How large an app icon grows under the pointer, 1 – 2. The usual is 1.24.
    pub magnified: f32,
    /// Stack apps into two rows when they do not fit in one. Off unless asked.
    pub two_rows: bool,
    /// App ids. `None` until the first change: then a few usual ones are used.
    pub pins: Option<Vec<String>>,
    pub hidden_apps: Vec<String>,
    pub icons: BTreeMap<String, String>,
    /// Plugins drawn inside another island instead of one of their own: the plugin's id and the island's name.
    pub inside: BTreeMap<String, String>,
    /// See open windows, their titles and which one is in front; without it only pinned apps show.
    pub watch_windows: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Plugins {
    /// Lists of plugins others publish, besides those that ship with the bar: https addresses of an `index.json`.
    pub lists: Vec<String>,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            theme: Theme::Auto,
            tint: 0.62,
            accent: String::new(),
            font: String::new(),
            style: MotionStyle::Springy,
            speed: MotionSpeed::Normal,
            scale: 1.0,
            edge_lights: Rgb::Off,
            edge_speed: 1.0,
            colours: Colours::default(),
            mine: Colours::default(),
        }
    }
}
impl Default for Bar {
    fn default() -> Self {
        use Island::*;
        Self {
            style: BarStyle::Islands,
            gap: 8.0,
            sizes: BTreeMap::new(),
            heights: BTreeMap::new(),
            lengths: BTreeMap::new(),
            shape: Form::Pill,
            shapes: BTreeMap::new(),
            corner: 0.6,
            order: vec![Disk, Memory, Cpu, Status, Pill, Apps],
            all_screens: true,
            screens: vec![],
            reserve_space: true,
            magnify: true,
            magnified: 1.24,
            two_rows: false,
            pins: None,
            hidden_apps: vec![],
            icons: BTreeMap::new(),
            inside: BTreeMap::new(),
            watch_windows: true,
        }
    }
}
impl Config {
    /// One bad value must not throw away the whole file, so each section is read on its own.
    pub fn parse(text: &str) -> Config {
        let Ok(t) = text.parse::<toml::Table>() else { return Config::default() };
        fn section<T: for<'a> Deserialize<'a> + Default + Serialize>(t: &toml::Table, k: &str) -> T {
            let Some(v) = t.get(k) else { return T::default() };
            if let Ok(x) = v.clone().try_into() {
                return x;
            }
            // Drop the keys that do not parse, keep the rest.
            let mut good = toml::Table::new();
            for (key, val) in v.as_table().into_iter().flatten() {
                let mut one = toml::Table::new();
                one.insert(key.clone(), val.clone());
                if toml::Value::Table(one).try_into::<T>().is_ok() {
                    good.insert(key.clone(), val.clone());
                }
            }
            toml::Value::Table(good).try_into().unwrap_or_default()
        }
        let mut c = Config { general: section(&t, "general"), look: section(&t, "look"), bar: section(&t, "bar"), dock: section(&t, "dock"), plugins: section(&t, "plugins") };
        c.repair();
        c
    }
    pub fn repair(&mut self) {
        let mut seen = std::collections::HashSet::new();
        self.bar.order.retain(|i| seen.insert(*i));
        for (must, at) in [(Island::Pill, self.bar.order.len() / 2), (Island::Status, 0), (Island::Apps, usize::MAX)] {
            if !self.bar.order.contains(&must) {
                self.bar.order.insert(at.min(self.bar.order.len()), must);
            }
        }
        self.look.tint = if self.look.tint.is_finite() { self.look.tint.clamp(0.3, 0.95) } else { 0.62 };
        if !self.look.accent.is_empty() && Color::parse(&self.look.accent).is_none() {
            self.look.accent.clear();
        }
        for set in [&mut self.look.colours, &mut self.look.mine] {
            for c in [&mut set.bubble, &mut set.text, &mut set.accent, &mut set.edge] {
                *c = Color::parse(c).map(Color::hex).unwrap_or_default();
            }
        }
        self.bar.gap = if self.bar.gap.is_finite() { self.bar.gap.clamp(0.0, 64.0) } else { 8.0 };
        self.bar.corner = if self.bar.corner.is_finite() { self.bar.corner.clamp(0.1, 1.0) } else { 0.6 };
        self.bar.magnified = if self.bar.magnified.is_finite() { self.bar.magnified.clamp(1.0, 2.0) } else { 1.24 };
        for map in [&mut self.bar.sizes, &mut self.bar.heights, &mut self.bar.lengths] {
            map.retain(|_, v| v.is_finite());
            for v in map.values_mut() {
                *v = v.clamp(0.5, 2.5);
            }
        }
        // An older file has one size for both; copy it across so a later save keeps the look.
        for (k, v) in self.bar.sizes.clone() {
            self.bar.heights.entry(k.clone()).or_insert(v);
            self.bar.lengths.entry(k).or_insert(v);
        }
        self.look.scale = if self.look.scale.is_finite() { self.look.scale.clamp(0.5, 2.5) } else { 1.0 };
        self.look.edge_speed = if self.look.edge_speed.is_finite() { self.look.edge_speed.clamp(0.25, 3.0) } else { 1.0 };
        self.dock.tile = self.dock.tile.clamp(24, 128);
        self.dock.magnified = self.dock.magnified.clamp(24, 160);
    }
    pub fn load(path: &Path) -> Config {
        let Some(t) = crate::store::read(path) else { return Config::default() };
        if t.parse::<toml::Table>().is_err() {
            // A slip made by hand would otherwise be lost for good with the next change.
            let _ = std::fs::copy(path, path.with_extension("broken.toml"));
        }
        Config::parse(&t)
    }
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let text = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        crate::store::write_atomic(path, text.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip() {
        let mut c = Config::default();
        c.bar.icons.insert("app".into(), "/x.png".into());
        c.bar.pins = Some(vec!["a".into()]);
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
    }
    #[test]
    fn one_bad_value_costs_one_value() {
        let c = Config::parse("[look]\ntint = \"lots\"\nscale = 1.5\n[general]\nname = \"Ola\"\nsize = \"gigantic\"\n[bar]\norder = [\"cpu\", \"cpu\"]\n");
        assert_eq!((c.look.scale, c.look.tint, c.general.name.as_str(), c.general.size), (1.5, 0.62, "Ola", Size::Normal));
        for must in [Island::Pill, Island::Apps, Island::Status] {
            assert_eq!(c.bar.order.iter().filter(|i| **i == must).count(), 1);
        }
        assert_eq!(Config::parse("not toml ["), Config::default());
    }
    #[test]
    fn plugins_have_a_place_in_the_order() {
        let c = Config::parse("[bar]\norder = [\"plugin:discord\", \"cpu\"]\n[bar.inside]\nweather = \"status\"\n[bar.sizes]\n\"plugin:discord\" = 1.2\n");
        assert!(c.bar.order.contains(&Island::plugin("discord")) && c.bar.order.contains(&Island::Cpu));
        assert_eq!(Island::plugin("discord").plugin_id(), Some("discord"));
        assert_eq!(c.bar.sizes[Island::plugin("discord").key()], 1.2);
        assert_eq!(c.bar.heights[Island::plugin("discord").key()], 1.2);
        assert_eq!(c.bar.lengths[Island::plugin("discord").key()], 1.2);
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
        let c = Config::parse("[bar.heights]\npill = 1.1\n[bar.lengths]\npill = 1.4\n");
        assert_eq!((c.bar.heights["pill"], c.bar.lengths["pill"]), (1.1, 1.4));
        for i in Island::ALL {
            assert_eq!(Island::from_key(i.key()), Some(*i));
        }
    }
    #[test]
    fn bubbles_have_shapes() {
        let c = Config::parse("[bar]\nshape = \"hexagon\"\ncorner = 7.0\n[bar.shapes]\ncpu = \"leaf\"\n");
        assert_eq!((c.bar.shape, c.bar.shapes["cpu"], c.bar.corner), (Form::Hexagon, Form::Leaf, 1.0));
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
        let c = Config::parse("[bar]\nshape = \"banana\"\ngap = 3.0\ntwo_rows = true\nmagnified = 9.0\n");
        assert_eq!((c.bar.shape, c.bar.gap, c.bar.two_rows, c.bar.magnified), (Form::Pill, 3.0, true, 2.0));
        assert!(!Config::default().bar.two_rows);
        assert!(c.bar.watch_windows, "a file from before the switch keeps showing what is open");
        assert!(!Config::parse("[bar]\nwatch_windows = false\n").bar.watch_windows);
        assert_eq!(Config::default().bar.magnified, 1.24);
        let c = Config::parse("[look]\nedge_lights = \"flow\"\nedge_speed = 9.0\n");
        assert_eq!((c.look.edge_lights, c.look.edge_speed), (Rgb::Flow, 3.0));
        assert_eq!(Config::parse("[look]\nedge_lights = \"sparkle\"\n").look.edge_lights, Rgb::Sparkle);
        assert_eq!(Config::default().look.edge_lights, Rgb::Off);
    }
    #[test]
    fn a_theme_of_ones_own() {
        let c = Config::parse("[look]\ntheme = \"custom\"\n[look.colours]\nbubble = \"#1E1E2E\"\ntext = \"blue\"\n");
        assert_eq!((c.look.theme, c.look.colours.bubble.as_str(), c.look.colours.text.as_str()), (Theme::Custom, "#1e1e2e", ""));
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
    }
    #[test]
    fn an_island_nobody_knows_costs_only_itself() {
        let c = Config::parse("[bar]\norder = [\"cpu\", \"ai\", \"status\", \"pill\", \"apps\", \"plugin:home-assistant\"]\n[ai]\nt3 = true\n");
        assert_eq!(c.bar.order, [Island::Cpu, Island::Status, Island::Pill, Island::Apps, Island::plugin("home-assistant")]);
    }
    #[test]
    fn a_broken_file_is_kept() {
        let p = std::env::temp_dir().join(format!("bbb-{}.toml", std::process::id()));
        std::fs::write(&p, "[look\ntint = 0.5").unwrap();
        assert_eq!(Config::load(&p), Config::default());
        let copy = p.with_extension("broken.toml");
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), "[look\ntint = 0.5");
        let _ = (std::fs::remove_file(p), std::fs::remove_file(copy));
    }
    #[test]
    fn values_are_clamped() {
        let c = Config::parse("[look]\ntint = 9.0\naccent = \"red\"\n[dock]\ntile = 0\n");
        assert_eq!((c.look.tint, c.look.accent.as_str(), c.dock.tile), (0.95, "", 24));
    }
}
