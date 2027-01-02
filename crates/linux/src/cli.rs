//! What the program does from a terminal, besides being the bar.

use bbb_plugins::{check, library, market, Library};
use serde_json::{Map, Value};
use std::path::Path;

pub const HELP: &str = "\
betterbottombar              the bar
betterbottombar --try        without reserving space at the edge of the screen
betterbottombar --quit       ends the one that runs
betterbottombar --install    copies it to ~/.local/bin and starts it with Plasma
betterbottombar --uninstall  undoes that

These change the settings; a bar that runs follows at once:
  --style dock|islands   a shelf of apps that magnify, or islands side by side
  --scale 1.25           everything larger or smaller, 0.5 – 2.5
  --size cpu=1.2         one island larger or smaller, height and length together
  --gap 12               space between islands (or drag a gap sideways)
  --shape hexagon        every bubble's shape, or one's: --shape cpu=leaf (cpu=same: as the rest)
                         (pill rounded square cut hexagon slanted leaf ticket tab)
  --corners 0.6          how much of a corner is rounded or cut away, 0.1 – 1
  --theme nord           plasma, dark, light, custom, or a ready one: guild-hall nord dracula
                         catppuccin gruvbox tokyo-night rose-pine solarized-light
  --colour text=#ffffff  a colour of the custom theme: bubble text accent edge
  --edge-lights flow     lights around each island: off, flow, chase, cycle,
                         rainbow, breathe, sparkle, gradient, pulse, theater,
                         scanner, meteor, comet, sinelon, ripple, bpm, fire
  --edge-speed 1.25      how fast those lights move, 0.25 – 3
  --monitors DP-1,DP-3   only on these (or: all)
  --reset-sizes          scale 1, gap 8, every island its usual size
  --tile 56              dock icons at rest (or drag the separator)
  --magnified 100        dock icons under the pointer

Plugins:
  plugin guide           everything there is to know to write one, for people and AIs
  plugin new ID [NAME]   a folder to start from
  plugin check DIR       runs one without a bar and tells what it does
        [--set KEY=VALUE]... [--seconds N]
  plugin icons WORD      icons with that word in their name
  plugin list            the ones that are installed
  plugin index DIR       an index.json for a folder of plugins, to publish as a list";

fn library() -> Library {
    Library::open(crate::desk::data_home().join("betterbottombar"), crate::desk::own_dir().join("plugins.json"))
}

pub fn plugin(args: &[String]) -> i32 {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    match a.as_slice() {
        ["guide"] => println!("{}", bbb_plugins::GUIDE),
        ["new", id, rest @ ..] => {
            let name = if rest.is_empty() { id.to_string() } else { rest.join(" ") };
            match library().sketch(id, &name, "") {
                Ok(d) => println!("{}\nTurn it on in the bar: right-click, Bar settings, Plugins. It starts again whenever its files change.", d.display()),
                Err(e) => return fail(&e),
            }
        }
        ["check", dir, rest @ ..] => {
            let (mut set, mut seconds, mut it) = (Map::new(), 3.0, rest.iter());
            while let Some(o) = it.next() {
                match (*o, it.next()) {
                    ("--seconds", Some(n)) => seconds = n.parse().unwrap_or(3.0),
                    ("--set", Some(kv)) if kv.contains('=') => {
                        let (k, v) = kv.split_once('=').unwrap();
                        set.insert(k.into(), serde_json::from_str(v).ok().filter(|v: &Value| v.is_boolean() || v.is_number()).unwrap_or_else(|| v.into()));
                    }
                    _ => return fail("check takes --set KEY=VALUE and --seconds N"),
                }
            }
            let (text, good) = check::check(Path::new(dir), &set, seconds);
            print!("{text}");
            return i32::from(!good);
        }
        ["icons", word] => {
            for i in bbb_plugins::icons_with(word) {
                println!("{i}");
            }
        }
        ["list"] => {
            let l = library();
            for (id, m) in &l.found {
                let s = l.state(id);
                let how = if l.runs(id) { "on" } else { "off" };
                match m {
                    Ok(m) => println!("{id}  {}  {how}  {}", m.version, if s.from == library::YOURS { "yours" } else { &s.from }),
                    Err(e) => println!("{id}  {e}"),
                }
            }
        }
        ["index", dir] => match market::index(Path::new(dir)) {
            Ok(t) => println!("{t}"),
            Err(e) => return fail(&e),
        },
        _ => return fail(HELP),
    }
    0
}

fn fail(s: &str) -> i32 {
    eprintln!("{s}");
    1
}
