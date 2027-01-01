//! What the desktop already knows: KDE's colours, installed apps and their icons.

use smooth_core::color::{rgb, Color, Palette};
use smooth_core::config::{Config, Theme};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tiny_skia::Pixmap;

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| "/".into())
}
fn config_home() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".config"))
}
fn data_dirs() -> Vec<PathBuf> {
    let mut v = vec![std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".local/share"))];
    let sys = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    v.extend(sys.split(':').filter(|s| !s.is_empty()).map(PathBuf::from));
    for extra in ["/var/lib/flatpak/exports/share", "/usr/share"] {
        if !v.iter().any(|p| p == Path::new(extra)) {
            v.push(extra.into());
        }
    }
    v.push(home().join(".local/share/flatpak/exports/share"));
    v
}

pub fn data_home() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".local/share"))
}

/// Where the settings are.
pub fn own_dir() -> PathBuf {
    config_home().join("betterbottombar")
}

/// This began as Smooth: its settings are taken along the first time, and left as they were.
pub fn take_over() {
    let (old, new) = (config_home().join("smooth/config.toml"), own_dir().join("config.toml"));
    if !new.exists() && old.is_file() {
        let _ = std::fs::create_dir_all(own_dir());
        if std::fs::copy(&old, &new).is_ok() {
            println!("settings taken over from {}", old.display());
        }
    }
}

/// Whether there is such a program.
pub fn has(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(program).is_file()))
}

/// One `key=value` from an ini file such as `kdeglobals`.
pub fn ini(path: &Path, group: &str, key: &str) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut inside = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            inside = line == format!("[{group}]");
        } else if inside {
            if let Some((k, v)) = line.split_once('=') {
                if k.trim() == key {
                    return Some(v.trim().to_string());
                }
            }
        }
    }
    None
}

fn kde_color(v: &str) -> Option<Color> {
    let p: Vec<f32> = v.split(',').filter_map(|x| x.trim().parse::<f32>().ok()).collect();
    (p.len() >= 3).then(|| Color { r: p[0] / 255.0, g: p[1] / 255.0, b: p[2] / 255.0, a: 1.0 })
}

/// The palette: Smooth's own, from KDE's accent and whether its colour scheme is dark.
pub fn palette(cfg: &Config) -> Palette {
    let kg = config_home().join("kdeglobals");
    let window = ini(&kg, "Colors:Window", "BackgroundNormal").and_then(|v| kde_color(&v));
    let dark = match cfg.look.theme {
        Theme::Dark => true,
        Theme::Light => false,
        _ => window.map_or(true, |c| c.luminance() < 0.3),
    };
    let accent = Color::parse(&cfg.look.accent)
        .or_else(|| ini(&kg, "General", "AccentColor").and_then(|v| kde_color(&v)))
        .or_else(|| ini(&kg, "Colors:Selection", "BackgroundNormal").and_then(|v| kde_color(&v)))
        .unwrap_or(rgb(0x7c8cff));
    let plain = Palette::new(dark, smooth_core::color::vivid(accent), cfg.look.tint);
    match cfg.look.theme {
        Theme::Custom => crate::theme::palette(&cfg.look.colours, plain, cfg.look.tint),
        _ => plain,
    }
}

/// An installed app, from its `.desktop` file.
#[derive(Clone, Debug, Default)]
pub struct App {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub exec: String,
    pub wm_class: String,
    pub path: PathBuf,
    /// Kept out of menus, by its own wish.
    pub hidden: bool,
    /// What the app offers besides starting: "New Window", "New Private Window", …, with their commands.
    pub actions: Vec<(String, String)>,
}

impl App {
    /// Its own action for another window, if it has one.
    pub fn new_window(&self) -> Option<&str> {
        self.actions.iter().find(|(n, e)| n.to_lowercase().contains("new window") || e.contains("--new-window")).map(|(_, e)| e.as_str())
    }
}

/// A desktop file's command line without its field codes, run through the shell so quoting holds.
pub fn run_exec(exec: &str) -> bool {
    let cmd: Vec<&str> = exec.split_whitespace().filter(|w| !(w.len() == 2 && w.starts_with('%'))).collect();
    if cmd.is_empty() {
        return false;
    }
    run_app(&["sh", "-c", &format!("exec {}", cmd.join(" "))])
}

pub struct Apps {
    pub all: HashMap<String, App>,
}

impl Apps {
    pub fn load() -> Self {
        let mut all = HashMap::new();
        for d in data_dirs().iter().rev() {
            walk(&d.join("applications"), "", &mut all);
        }
        Self { all }
    }

    /// The app a window belongs to, from what the window calls itself.
    pub fn for_window(&self, app_id: &str) -> Option<&App> {
        if app_id.is_empty() {
            return None;
        }
        let id = app_id.trim_end_matches(".desktop");
        let lower = id.to_lowercase();
        self.all
            .get(id)
            .or_else(|| self.all.values().find(|a| a.wm_class.eq_ignore_ascii_case(id)))
            .or_else(|| self.all.values().find(|a| a.id.to_lowercase() == lower))
            .or_else(|| self.all.values().find(|a| a.id.to_lowercase().rsplit('.').next() == Some(lower.as_str())))
            .or_else(|| self.all.values().find(|a| a.exec.split_whitespace().next().map(|e| e.rsplit('/').next().unwrap_or(e).to_lowercase()) == Some(lower.clone())))
    }

    pub fn launch(&self, id: &str) {
        let Some(app) = self.all.get(id) else { return };
        // KIO starts it as Plasma's launchers do: field codes, startup feedback, a systemd unit of its own.
        // (`kstart --application` in Plasma 6.8 answers "No such service" and never returns.)
        let path = app.path.to_string_lossy();
        if !run(&["kioclient", "exec", &path]) && !run(&["gtk-launch", id]) {
            run_exec(&app.exec);
        }
    }

    /// Another window: the app's own "New Window" action, else starting it again.
    pub fn new_window(&self, id: &str) {
        match self.all.get(id).and_then(|a| a.new_window()) {
            Some(exec) => {
                run_exec(exec);
            }
            None => self.launch(id),
        }
    }
}

/// A program to start. The bar's threads hold back SIGTERM and SIGINT, for one of them to wait for, and
/// what they start would inherit that and never end when asked to.
pub fn command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    use std::os::unix::process::CommandExt;
    let mut c = std::process::Command::new(program);
    // SAFETY: only async-signal-safe calls between fork and exec.
    unsafe {
        c.pre_exec(|| {
            let mut none: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut none);
            libc::pthread_sigmask(libc::SIG_SETMASK, &none, std::ptr::null_mut());
            Ok(())
        });
    }
    c
}

/// Something to run and forget: it is waited for on a thread of its own, so none is left behind.
pub fn run(args: &[&str]) -> bool {
    let Some((first, rest)) = args.split_first() else { return false };
    let child = command(first).args(rest).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
    match child {
        Ok(mut c) => {
            std::thread::spawn(move || {
                let _ = c.wait();
            });
            true
        }
        Err(_) => false,
    }
}

/// An app, in a systemd scope of its own as Plasma starts them: it does not belong to the bar, and
/// stays open when the bar is restarted or ends.
pub fn run_app(args: &[&str]) -> bool {
    // Without the user's systemd, systemd-run starts but gets nowhere.
    if !std::env::var_os("XDG_RUNTIME_DIR").is_some_and(|d| Path::new(&d).join("systemd/private").exists()) {
        return run(args);
    }
    let mut v = vec!["systemd-run", "--user", "--scope", "--slice=app.slice", "--collect", "--quiet", "--"];
    v.extend_from_slice(args);
    run(&v) || run(args)
}

fn walk(dir: &Path, prefix: &str, out: &mut HashMap<String, App>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            walk(&p, &format!("{prefix}{name}-"), out);
        } else if let Some(stem) = name.strip_suffix(".desktop") {
            let id = format!("{prefix}{stem}");
            if let Some(app) = parse_desktop(&p, &id) {
                out.insert(id, app);
            } else {
                out.remove(&id);
            }
        }
    }
}

fn parse_desktop(p: &Path, id: &str) -> Option<App> {
    let text = std::fs::read_to_string(p).ok()?;
    let mut app = App { id: id.into(), path: p.to_path_buf(), ..Default::default() };
    let mut inside = false;
    // An action being read: its name and command.
    let mut action: Option<(String, String)> = None;
    let lang = std::env::var("LANG").ok().and_then(|l| l.split(['_', '.']).next().map(str::to_string)).unwrap_or_default();
    let mut local_name = None;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            if let Some(a) = action.take().filter(|a| !a.0.is_empty() && !a.1.is_empty()) {
                app.actions.push(a);
            }
            inside = line == "[Desktop Entry]";
            if line.starts_with("[Desktop Action ") {
                action = Some(Default::default());
            }
            continue;
        }
        if let Some(a) = &mut action {
            if let Some((k, v)) = line.split_once('=') {
                match k.trim() {
                    "Name" => a.0 = v.trim().into(),
                    "Exec" => a.1 = v.trim().into(),
                    _ => {}
                }
            }
            continue;
        }
        if !inside {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let (k, v) = (k.trim(), v.trim());
        match k {
            "Name" => app.name = v.into(),
            _ if k == format!("Name[{lang}]") => local_name = Some(v.to_string()),
            "Icon" => app.icon = v.into(),
            "Exec" => app.exec = v.into(),
            "StartupWMClass" => app.wm_class = v.into(),
            "NoDisplay" => app.hidden = v == "true",
            "Hidden" if v == "true" => return None,
            "Type" if v != "Application" => return None,
            _ => {}
        }
    }
    if let Some(a) = action.take().filter(|a| !a.0.is_empty() && !a.1.is_empty()) {
        app.actions.push(a);
    }
    if let Some(n) = local_name {
        app.name = n;
    }
    Some(app)
}

/// Icons from the icon theme, at the size they are drawn at, kept once found.
pub struct Icons {
    themes: Vec<String>,
    roots: Vec<PathBuf>,
    found: HashMap<(String, u32), Option<std::rc::Rc<Pixmap>>>,
    /// Every icon of every theme, built the first time a name is not where icons usually are.
    index: Option<HashMap<String, PathBuf>>,
}

impl Icons {
    pub fn new() -> Self {
        let kg = config_home().join("kdeglobals");
        let first = ini(&kg, "Icons", "Theme").unwrap_or_else(|| "breeze".into());
        let mut roots: Vec<PathBuf> = vec![home().join(".icons")];
        roots.extend(data_dirs().into_iter().map(|d| d.join("icons")));
        let mut themes = vec![];
        let mut todo = vec![first];
        while let Some(t) = todo.pop() {
            if themes.contains(&t) {
                continue;
            }
            for r in &roots {
                if let Some(inh) = ini(&r.join(&t).join("index.theme"), "Icon Theme", "Inherits") {
                    todo.extend(inh.split(',').rev().map(|s| s.trim().to_string()));
                    break;
                }
            }
            themes.push(t);
        }
        for t in ["breeze", "hicolor"] {
            if !themes.iter().any(|x| x == t) {
                themes.push(t.into());
            }
        }
        Self { themes, roots, found: HashMap::new(), index: None }
    }

    pub fn get(&mut self, name: &str, px: u32) -> Option<std::rc::Rc<Pixmap>> {
        if name.is_empty() {
            return None;
        }
        let key = (name.to_string(), px);
        if let Some(v) = self.found.get(&key) {
            return v.clone();
        }
        let v = self.find(name).and_then(|p| load(&p, px)).map(std::rc::Rc::new);
        self.found.insert(key, v.clone());
        v
    }

    /// The picture on the start button: an icon's name or a file. Symbols of one colour take the bar's,
    /// as Plasma colours them; they are drawn dark, and would be lost on dark glass.
    pub fn logo(&mut self, name: &str, px: u32, ink: Color, accent: Color) -> Option<std::rc::Rc<Pixmap>> {
        let hex = |c: Color| format!("#{:02x}{:02x}{:02x}", (c.r * 255.0).round() as u8, (c.g * 255.0).round() as u8, (c.b * 255.0).round() as u8);
        let (ink, accent) = (hex(ink), hex(accent));
        let key = (format!("logo {ink} {accent} {name}"), px);
        if let Some(v) = self.found.get(&key) {
            return v.clone();
        }
        let v = self.find(name).and_then(|p| picture(&p, px, &ink, &accent)).map(std::rc::Rc::new);
        self.found.insert(key, v.clone());
        v
    }

    fn find(&mut self, name: &str) -> Option<PathBuf> {
        if let Some(p) = self.near(name) {
            return Some(p);
        }
        if self.index.is_none() {
            self.index = Some(self.build_index());
        }
        let idx = self.index.as_ref()?;
        idx.get(name).or_else(|| idx.get(&format!("{name}-symbolic"))).cloned()
    }

    pub fn exists(&self, name: &str) -> bool {
        self.near(name).is_some()
    }

    /// Where icons usually are.
    fn near(&self, name: &str) -> Option<PathBuf> {
        if name.starts_with('/') {
            return Some(PathBuf::from(name));
        }
        const DIRS: &[&str] = &[
            "scalable/apps",
            "apps/48",
            "48x48/apps",
            "apps/64",
            "64x64/apps",
            "128x128/apps",
            "256x256/apps",
            "apps/scalable",
            "96x96/apps",
            "32x32/apps",
            "512x512/apps",
            "status/24",
            "actions/24",
            "places/48",
            "devices/48",
            "scalable/status",
            "scalable/places",
            "scalable/devices",
            "places/96",
            "places/64",
        ];
        for t in &self.themes {
            for r in &self.roots {
                let base = r.join(t);
                if !base.is_dir() {
                    continue;
                }
                for d in DIRS {
                    for ext in ["svg", "png", "svgz"] {
                        let p = base.join(d).join(format!("{name}.{ext}"));
                        if p.is_file() {
                            return Some(p);
                        }
                    }
                }
            }
        }
        for ext in ["svg", "png"] {
            let p = PathBuf::from(format!("/usr/share/pixmaps/{name}.{ext}"));
            if p.is_file() {
                return Some(p);
            }
        }
        // Some distributions keep their logo beside the themes.
        for r in &self.roots {
            for ext in ["svg", "png"] {
                let p = r.join(format!("{name}.{ext}"));
                if p.is_file() {
                    return Some(p);
                }
            }
        }
        None
    }

    /// Themes in order of preference; within one, scalable first, then the largest size.
    fn build_index(&self) -> HashMap<String, PathBuf> {
        fn walk(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
            let Ok(rd) = std::fs::read_dir(dir) else { return };
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() && depth < 4 {
                    walk(&p, depth + 1, out);
                } else if matches!(p.extension().and_then(|e| e.to_str()), Some("svg" | "png")) {
                    out.push(p);
                }
            }
        }
        fn score(p: &Path) -> u32 {
            let s = p.to_string_lossy();
            if s.contains("scalable") {
                return 10_000;
            }
            p.components().filter_map(|c| c.as_os_str().to_str()).filter_map(|c| c.split('x').next().and_then(|n| n.split('@').next()).and_then(|n| n.parse::<u32>().ok())).max().unwrap_or(1)
        }
        let mut out: HashMap<String, PathBuf> = HashMap::new();
        for t in self.themes.iter().rev() {
            let mut files = vec![];
            for r in &self.roots {
                walk(&r.join(t), 0, &mut files);
            }
            let mut best: HashMap<String, (u32, PathBuf)> = HashMap::new();
            for f in files {
                let Some(stem) = f.file_stem().and_then(|s| s.to_str()).map(str::to_string) else { continue };
                let sc = score(&f);
                if best.get(&stem).is_none_or(|b| sc > b.0) {
                    best.insert(stem, (sc, f));
                }
            }
            // Later (preferred) themes overwrite earlier ones.
            out.extend(best.into_iter().map(|(k, v)| (k, v.1)));
        }
        out
    }
}

/// This system's own logo, as its makers name it: what to call it and its icon.
pub fn distribution() -> Option<(String, String)> {
    let t = std::fs::read_to_string("/etc/os-release").ok()?;
    let get = |k: &str| t.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')).map(|v| v.trim_matches('"').to_string()).filter(|v| !v.is_empty());
    let name = get("NAME")?;
    Some((name.trim_end_matches(" Linux").to_string(), get("LOGO")?))
}

/// Any picture, made to fit a square of `px`.
fn picture(p: &Path, px: u32, ink: &str, accent: &str) -> Option<Pixmap> {
    if std::fs::metadata(p).ok()?.len() > 64 << 20 {
        return None;
    }
    if p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("svg")) {
        let mut text = std::fs::read_to_string(p).ok()?;
        let themed = text.contains("ColorScheme-");
        for (class, c) in [(".ColorScheme-Text", ink), (".ColorScheme-Highlight", accent), (".ColorScheme-Accent", accent)] {
            text = recolour(&text, class, c);
        }
        let mut pm = render(text.as_bytes(), px)?;
        if !themed && p.file_stem().is_some_and(|s| s.to_string_lossy().ends_with("-symbolic")) {
            let v = u32::from_str_radix(&ink[1..], 16).ok()?;
            for q in pm.data_mut().chunks_exact_mut(4) {
                let a = q[3] as u32;
                q.copy_from_slice(&[((v >> 16 & 255) * a / 255) as u8, ((v >> 8 & 255) * a / 255) as u8, ((v & 255) * a / 255) as u8, a as u8]);
            }
        }
        return Some(pm);
    }
    let mut r = image::ImageReader::open(p).ok()?.with_guessed_format().ok()?;
    let mut most = image::Limits::default();
    (most.max_image_width, most.max_image_height) = (Some(12_000), Some(12_000));
    r.limits(most);
    let mut img = r.decode().ok()?.to_rgba8();
    // Premultiplied first, or the colour of what is transparent bleeds into the edges.
    for q in img.pixels_mut() {
        let a = q[3] as u32;
        for c in 0..3 {
            q[c] = (q[c] as u32 * a / 255) as u8;
        }
    }
    let k = px as f32 / img.width().max(img.height()) as f32;
    let (w, h) = (((img.width() as f32 * k).round() as u32).clamp(1, px), ((img.height() as f32 * k).round() as u32).clamp(1, px));
    let small = image::imageops::resize(&img, w, h, image::imageops::FilterType::Triangle);
    let mut pm = Pixmap::new(px, px)?;
    let (x0, y0) = ((px - w) / 2, (px - h) / 2);
    for (x, y, q) in small.enumerate_pixels() {
        let at = (((y + y0) * px + x + x0) * 4) as usize;
        pm.data_mut()[at..at + 4].copy_from_slice(&[q[0].min(q[3]), q[1].min(q[3]), q[2].min(q[3]), q[3]]);
    }
    Some(pm)
}

/// Gives a class in an icon's style sheet another colour: `.ColorScheme-Text { color:#232629; }`.
fn recolour(svg: &str, class: &str, to: &str) -> String {
    let (Some(at), true) = (svg.find(class), to.starts_with('#')) else { return svg.into() };
    let Some(end) = svg[at..].find('}').map(|e| at + e) else { return svg.into() };
    let Some(from) = svg[at..end].find("color:").map(|c| at + c + 6) else { return svg.into() };
    let till = svg[from..end].find(';').map_or(end, |e| from + e);
    format!("{}{to}{}", &svg[..from], &svg[till..])
}

pub fn load(p: &Path, px: u32) -> Option<Pixmap> {
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
    if ext == "png" {
        return Pixmap::load_png(p).ok();
    }
    render(&std::fs::read(p).ok()?, px)
}

fn render(data: &[u8], px: u32) -> Option<Pixmap> {
    let tree = resvg::usvg::Tree::from_data(data, &resvg::usvg::Options::default(), &resvg::usvg::Resolvers::default()).ok()?;
    let size = tree.size();
    let s = px as f32 / size.width().max(size.height());
    let mut pm = Pixmap::new(px, px)?;
    let t = tiny_skia::Transform::from_row(s, 0.0, 0.0, s, (px as f32 - size.width() * s) / 2.0, (px as f32 - size.height() * s) / 2.0);
    resvg::render(&tree, t, &mut pm.as_mut());
    Some(pm)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbols_take_the_bars_colour() {
        let svg = "<svg><style>.ColorScheme-Text { color:#232629; } .ColorScheme-Accent { color: #3daee9 }</style></svg>";
        assert_eq!(recolour(svg, ".ColorScheme-Text", "#ffffff"), svg.replace("#232629", "#ffffff"));
        assert_eq!(recolour(svg, ".ColorScheme-Accent", "#00ff00"), svg.replace(" #3daee9 ", "#00ff00"));
        assert_eq!(recolour(svg, ".ColorScheme-Highlight", "#00ff00"), svg);
    }

    #[test]
    fn a_picture_fits_its_square() {
        let d = std::env::temp_dir().join(format!("bbb-logo-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        // Wide, and named as something it is not.
        let p = d.join("wide.jpg");
        image::RgbaImage::from_pixel(400, 100, image::Rgba([255, 0, 0, 255])).save_with_format(&p, image::ImageFormat::Png).unwrap();
        let pm = picture(&p, 40, "#ffffff", "#ffffff").unwrap();
        let at = |x: u32, y: u32| pm.pixel(x, y).unwrap();
        assert_eq!((pm.width(), pm.height()), (40, 40));
        assert_eq!((at(20, 20).red(), at(20, 20).alpha(), at(20, 5).alpha(), at(20, 35).alpha()), (255, 255, 0, 0));
        std::fs::write(d.join("no.png"), "nothing").unwrap();
        assert!(picture(&d.join("no.png"), 40, "#ffffff", "#ffffff").is_none());
        let s = d.join("x-symbolic.svg");
        std::fs::write(&s, "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 10 10'><rect width='10' height='10' fill='#2e3436'/></svg>").unwrap();
        assert_eq!(picture(&s, 10, "#ffffff", "#ffffff").unwrap().pixel(5, 5).unwrap().red(), 255);
        let _ = std::fs::remove_dir_all(&d);
    }
}
