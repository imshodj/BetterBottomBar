//! Settings. One TOML file; anything missing or wrong falls back to its default.
use crate::color::Color;
use crate::feeds::Town;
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

choice!(Edge { Bottom, Top });
choice!(
    /// Islands side by side, or one shelf of apps that magnify under the pointer.
    BarStyle { Islands, Dock }
);
choice!(
    /// The outline of an island.
    Form { Pill, Rounded, Square, Cut, Hexagon, Slanted, Leaf, Ticket, Tab }
);
choice!(
    /// When the bar leaves by itself.
    Hide { Never, Covered, Always }
);
choice!(
    /// Which limit of an account stands for all of them.
    Number { Fullest, Session, Week }
);
choice!(
    /// What the numbers and rings of the AI limits stand for.
    Count { Left, Used }
);
choice!(
    /// How much of the AI limits the bar shows: only rings, one inside the other, or also words.
    Detail { Rings, Numbers, Names }
);
choice!(
    /// Which news of the agents in T3 Code the pill tells: none, only when one cannot go on alone, or also when one is done.
    Agents { Off, Needed, All }
);
choice!(
    /// Where an AI account is shown.
    Seat { Bar, Panel, Hidden }
);
choice!(Glass { Live, Wallpaper, Solid });
choice!(
    /// What goes around a bubble of the custom theme: a thin line, or carved gold and wood.
    Trim { Thin, Moulding }
);
choice!(Theme { Dark, Light, Auto, Custom });
choice!(MotionStyle { Springy, Calm });
choice!(MotionSpeed { Normal, Relaxed, Snappy });
choice!(Clock { Auto, H24, H12 });
choice!(Units { Celsius, Fahrenheit });
choice!(Lang { Auto, En, Pl });
choice!(Size { Normal, Small, Large, Larger });
choice!(Engine { Google, DuckDuckGo, Bing, Brave });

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

impl Engine {
    pub fn url(self, q: &str) -> String {
        let base = match self {
            Engine::Google => "https://www.google.com/search?q=",
            Engine::DuckDuckGo => "https://duckduckgo.com/?q=",
            Engine::Bing => "https://www.bing.com/search?q=",
            Engine::Brave => "https://search.brave.com/search?q=",
        };
        format!("{base}{}", crate::search::encode(q))
    }
    pub fn name(self) -> &'static str {
        match self {
            Engine::Google => "Google",
            Engine::DuckDuckGo => "DuckDuckGo",
            Engine::Bing => "Bing",
            Engine::Brave => "Brave",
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
    Ai,
    Github,
    ScreenTime,
    Wallpaper,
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
            Island::Ai => "ai",
            Island::Github => "github",
            Island::ScreenTime => "screen-time",
            Island::Wallpaper => "wallpaper",
            Island::Plugin(k) => k,
        }
    }
    pub const ALL: &'static [Island] =
        &[Island::Status, Island::Pill, Island::Apps, Island::Memory, Island::Cpu, Island::Disk, Island::Network, Island::Ai, Island::Github, Island::ScreenTime, Island::Wallpaper];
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
    pub home: Home,
    pub weather: WeatherCfg,
    pub search: SearchCfg,
    pub alerts: Alerts,
    pub games: Games,
    pub feeds: Feeds,
    pub ai: Ai,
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    pub language: Lang,
    pub name: String,
    pub size: Size,
    pub replace_taskbar: bool,
    pub win_key: bool,
    pub alt_tab: bool,
    pub media_keys: bool,
    /// Win+V opens our list of copied things.
    pub clips_key: bool,
    pub clock: Clock,
    pub week_starts_monday: bool,
    pub welcomed: bool,
    /// Ask GitHub for new versions.
    pub updates: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub theme: Theme,
    pub glass: Glass,
    /// 0.3 (clear) – 0.95 (nearly solid).
    pub tint: f32,
    /// `#rrggbb`; empty follows the wallpaper.
    pub accent: String,
    pub font: String,
    pub style: MotionStyle,
    pub speed: MotionSpeed,
    pub marquee: bool,
    pub album_colour: bool,
    /// Everything on the bar at once, 0.5 – 2.5, on top of `general.size`.
    pub scale: f32,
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
    pub sizes: BTreeMap<String, f32>,
    /// The outline of every island, and of those that have their own, by name.
    pub shape: Form,
    pub shapes: BTreeMap<String, Form>,
    /// How much of a corner is rounded or cut away, where the shape leaves that open: 0.1 – 1, of half the height.
    pub corner: f32,
    pub edge: Edge,
    pub order: Vec<Island>,
    pub all_screens: bool,
    /// Only on these, by connector (`DP-1`). Empty leaves it to `all_screens`.
    pub screens: Vec<String>,
    pub hide: Hide,
    /// Only while the bar never hides.
    pub reserve_space: bool,
    pub magnify: bool,
    pub labels: bool,
    /// App ids. `None` until the first change: then the taskbar's own pins are used.
    pub pins: Option<Vec<String>>,
    pub hidden_apps: Vec<String>,
    pub icons: BTreeMap<String, String>,
    pub start_pins: Option<Vec<String>>,
    /// Plugins drawn inside another island instead of one of their own: the plugin's id and the island's name.
    pub inside: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Plugins {
    /// Lists of plugins others publish, besides those that ship with the bar: https addresses of an `index.json`.
    pub lists: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Home {
    pub media: bool,
    pub timer: bool,
    pub stash: bool,
    pub todo: bool,
    pub notifications: bool,
    pub calendar: bool,
    pub focus_minutes: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WeatherCfg {
    pub town: Option<Town>,
    pub units: Units,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchCfg {
    pub engine: Engine,
    pub files: bool,
    pub recent: bool,
    /// Every app below the pins in Start; without it the search still finds them.
    pub all_apps: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Alerts {
    pub do_not_disturb: bool,
    pub in_pill: bool,
    pub codes: bool,
    pub seconds: u32,
    pub agents: Agents,
    /// Screenshots wait in the pill for a moment, to be dragged somewhere.
    pub shots: bool,
    pub muted: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Games {
    pub step_aside: bool,
    pub exes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Feeds {
    pub github: String,
    pub calendars: Vec<String>,
    pub clipboard: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ai {
    /// Read what T3 Code knows.
    pub t3: bool,
    pub codex: bool,
    /// Files and https addresses with numbers of one's own.
    pub sources: Vec<String>,
    pub number: Number,
    pub count: Count,
    pub detail: Detail,
    pub warn: bool,
    /// By account. For the others see `usage::seats`.
    pub accounts: BTreeMap<String, Seat>,
}

impl Default for General {
    fn default() -> Self {
        Self {
            language: Lang::Auto,
            name: String::new(),
            size: Size::Normal,
            replace_taskbar: true,
            win_key: true,
            alt_tab: true,
            media_keys: true,
            clips_key: true,
            clock: Clock::Auto,
            week_starts_monday: true,
            welcomed: false,
            updates: true,
        }
    }
}
impl Default for Look {
    fn default() -> Self {
        Self {
            theme: Theme::Auto,
            glass: Glass::Live,
            tint: 0.62,
            accent: String::new(),
            font: String::new(),
            style: MotionStyle::Springy,
            speed: MotionSpeed::Normal,
            marquee: true,
            album_colour: true,
            scale: 1.0,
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
            shape: Form::Pill,
            shapes: BTreeMap::new(),
            corner: 0.6,
            edge: Edge::Bottom,
            order: vec![Disk, Memory, Cpu, Status, Pill, Apps, Ai],
            all_screens: true,
            screens: vec![],
            hide: Hide::Never,
            reserve_space: true,
            magnify: true,
            labels: true,
            pins: None,
            hidden_apps: vec![],
            icons: BTreeMap::new(),
            start_pins: None,
            inside: BTreeMap::new(),
        }
    }
}
impl Default for Home {
    fn default() -> Self {
        Self { media: true, timer: true, stash: true, todo: true, notifications: true, calendar: true, focus_minutes: 25 }
    }
}
impl Default for WeatherCfg {
    fn default() -> Self {
        Self { town: None, units: Units::Celsius }
    }
}
impl Default for SearchCfg {
    fn default() -> Self {
        Self { engine: Engine::Google, files: true, recent: true, all_apps: true }
    }
}
impl Default for Alerts {
    fn default() -> Self {
        Self { do_not_disturb: false, in_pill: true, codes: true, seconds: 6, agents: Agents::Off, shots: true, muted: vec![] }
    }
}
impl Default for Games {
    fn default() -> Self {
        Self { step_aside: true, exes: vec![] }
    }
}
impl Default for Feeds {
    fn default() -> Self {
        Self { github: String::new(), calendars: vec![], clipboard: true }
    }
}

impl Default for Ai {
    fn default() -> Self {
        Self { t3: true, codex: true, sources: vec![], number: Number::Fullest, count: Count::Left, detail: Detail::Rings, warn: true, accounts: BTreeMap::new() }
    }
}
impl Ai {
    /// What to show for a limit of which this share, 0–1, is used.
    pub fn shown(&self, used: f32) -> f32 {
        match self.count {
            Count::Left => 1.0 - used,
            Count::Used => used,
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
        let mut c = Config {
            general: section(&t, "general"),
            look: section(&t, "look"),
            bar: section(&t, "bar"),
            home: section(&t, "home"),
            weather: section(&t, "weather"),
            search: section(&t, "search"),
            alerts: section(&t, "alerts"),
            games: section(&t, "games"),
            feeds: section(&t, "feeds"),
            ai: section(&t, "ai"),
            dock: section(&t, "dock"),
            plugins: section(&t, "plugins"),
        };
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
        self.bar.sizes.retain(|_, v| v.is_finite());
        for v in self.bar.sizes.values_mut() {
            *v = v.clamp(0.5, 2.5);
        }
        self.look.scale = if self.look.scale.is_finite() { self.look.scale.clamp(0.5, 2.5) } else { 1.0 };
        self.dock.tile = self.dock.tile.clamp(24, 128);
        self.dock.magnified = self.dock.magnified.clamp(24, 160);
        self.alerts.seconds = self.alerts.seconds.clamp(2, 60);
        self.home.focus_minutes = self.home.focus_minutes.clamp(1, 240);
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
        c.bar.icons.insert("app".into(), "C:\\x.png".into());
        c.weather.town = Some(Town { name: "Łódź".into(), region: "PL".into(), lat: 51.7, lon: 19.4 });
        c.bar.pins = Some(vec!["a".into()]);
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
    }
    #[test]
    fn one_bad_value_costs_one_value() {
        let c = Config::parse("[look]\ntint = \"lots\"\nglass = \"solid\"\n[general]\nname = \"Ola\"\nsize = \"gigantic\"\n[bar]\norder = [\"cpu\", \"cpu\"]\n");
        assert_eq!((c.look.glass, c.look.tint, c.general.name.as_str(), c.general.size), (Glass::Solid, 0.62, "Ola", Size::Normal));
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
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
        for i in Island::ALL {
            assert_eq!(Island::from_key(i.key()), Some(*i));
        }
    }
    #[test]
    fn bubbles_have_shapes() {
        let c = Config::parse("[bar]\nshape = \"hexagon\"\ncorner = 7.0\n[bar.shapes]\ncpu = \"leaf\"\n");
        assert_eq!((c.bar.shape, c.bar.shapes["cpu"], c.bar.corner), (Form::Hexagon, Form::Leaf, 1.0));
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
        let c = Config::parse("[bar]\nshape = \"banana\"\ngap = 3.0\n");
        assert_eq!((c.bar.shape, c.bar.gap), (Form::Pill, 3.0));
    }
    #[test]
    fn a_theme_of_ones_own() {
        let c = Config::parse("[look]\ntheme = \"custom\"\n[look.colours]\nbubble = \"#1E1E2E\"\ntext = \"blue\"\n");
        assert_eq!((c.look.theme, c.look.colours.bubble.as_str(), c.look.colours.text.as_str()), (Theme::Custom, "#1e1e2e", ""));
        assert_eq!(Config::parse(&toml::to_string_pretty(&c).unwrap()), c);
    }
    #[test]
    fn limits_count_down_unless_told_otherwise() {
        let ai = |s: &str| Config::parse(s).ai;
        assert_eq!((ai("").shown(0.25), ai("[ai]\ncount = \"used\"\n").shown(0.25)), (0.75, 0.25));
    }
    #[test]
    fn a_broken_file_is_kept() {
        let p = std::env::temp_dir().join(format!("smooth-{}.toml", std::process::id()));
        std::fs::write(&p, "[look\ntint = 0.5").unwrap();
        assert_eq!(Config::load(&p), Config::default());
        let copy = p.with_extension("broken.toml");
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), "[look\ntint = 0.5");
        let _ = (std::fs::remove_file(p), std::fs::remove_file(copy));
    }
    #[test]
    fn values_are_clamped() {
        let c = Config::parse("[look]\ntint = 9.0\naccent = \"red\"\n[alerts]\nseconds = 0\n");
        assert_eq!((c.look.tint, c.look.accent.as_str(), c.alerts.seconds), (0.95, "", 2));
    }
}
