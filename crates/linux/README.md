# The bar

A bar of glass islands with plugins, on **KDE Plasma 6 under Wayland**.

```
cargo linux                         # = cargo build --release -p betterbottombar-linux
./target/release/betterbottombar --try       # beside your panels, reserves no space
./target/release/betterbottombar             # the real thing: keeps windows clear of it
./target/release/betterbottombar --install   # ~/.local/bin/betterbottombar, started with Plasma
betterbottombar --quit | --uninstall
betterbottombar --scale 1.25                 # everything larger or smaller, 0.5 – 2.5
betterbottombar --size cpu=1.2               # one island (status pill apps memory cpu disk network)
betterbottombar --gap 12                     # space between islands, 0 – 64
betterbottombar --monitors DP-1,DP-3          # only on these, or: all
betterbottombar --shape hexagon               # every bubble: pill rounded square cut hexagon slanted leaf ticket tab
betterbottombar --shape cpu=leaf              # only one (cpu=same: as the others again)
betterbottombar --corners 0.6                 # how much of a corner is rounded or cut away, 0.1 – 1
betterbottombar --theme nord                  # plasma dark light custom, or guild-hall dracula catppuccin gruvbox tokyo-night …
betterbottombar --colour bubble=#1e1e2e       # a colour of the custom theme: bubble text accent edge
betterbottombar --reset-sizes                # scale 1, gap 8, every island its usual size
betterbottombar --style dock | islands       # a cupertino-dock style shelf, or the islands
betterbottombar --tile 56 --magnified 100    # the dock's icons at rest and under the pointer
```

The running bar follows the config file as soon as it changes, by hand or through these.

Settings live in `~/.config/betterbottombar/config.toml`.
`BBB_DEBUG=1` prints how long each screen takes to draw.

## Plugins

Right-click the bar, *Bar settings*, *Plugins*. The marketplace has Home Assistant, UniFi Protect, Discord, Shortcuts, Batteries,
Power profile and Weather, and whatever the lists under `[plugins] lists` in the config offer. Before one is turned on it says
what it will be able to do. It sits in a bubble of its own or inside another (its settings, *Place*).

A plugin is a folder with a `plugin.toml` and a `main.js`, in `~/.local/share/betterbottombar/plugins`. It runs in a
JavaScript engine that has neither files nor network of its own; all it can do goes through `bar`, checked against the
permissions it was given. A plugin allowed to run any program (`run = ["*"]`, as Shortcuts is) can do whatever you can.
The whole interface is in [GUIDE.md](../plugins/GUIDE.md), also `betterbottombar plugin guide`.

*Make one with AI* asks what it should do, makes a folder with that guide in it and opens `claude`, `codex` or `gemini`
there, whichever is installed. The plugin starts again whenever its files change.

### UniFi Protect

One button; a click unfolds all cameras above the bar, a click on one makes it large, *Open Protect* opens the console in
the browser. It needs the console's local address and an API key (on the console: *Settings*, *Control Plane*,
*Integrations*), not a login. The pictures are stills, fetched anew about every two seconds, a large one about every
second, and only while the panel is open. The first time it asks whether to trust the console's own certificate; the key is
not sent before that.

Settings of plugins, tokens among them, are kept in `~/.config/betterbottombar/plugins.json`, readable only by you but
not encrypted.

## How it works

- one `wlr-layer-shell` surface per screen, painted with tiny-skia into shared memory;
- KWin's blur behind the islands (`ext-background-effect-v1`), traced around their outlines;
- springs sampled on frame callbacks, only while something moves;
- windows from `org_kde_plasma_window_management`, music from MPRIS, woken by its signals;
- load from `/proc/stat`, `/proc/meminfo`, `/proc/net/dev` and `statvfs`;
- Start opens Plasma's own launcher (`activateLauncherMenu`), else KRunner;
- pins are `bar.pins` in the config; on first run the ones from cupertino-dock, if it is there.

Measured on a Ryzen 7 5800X with four 1440p screens: first frame 85 ms after starting, about 2 ms to draw a
screen, 0.7 % of one core while music plays and nothing is touched, 25 MB resident.

## What works

- the islands: disks, memory, processor with its chart, network, volume (click mutes, scroll changes it), date and
  time, the pill, apps;
- reordering by hand: drag an island sideways to put it where you want (`order` under `[bar]`);
- resizing by hand, in 5 % steps, kept when you let go: drag an island up or down to change its height; right-click it for height and length apart (`heights` and `lengths` under `[bar]`). *Reset islands to 100%* puts every island back to its usual size. In a
  gap between two (the pointer turns into arrows) drag sideways for more or less space, up or down for everything;
- the shape of the bubbles, all of them or one at a time: *Bar settings*, *Shape of the bubbles* (`shape`, `shapes` and
  `corner` under `[bar]`; islands style only). Slanted ones nest into each other;
- a theme of your own: *Bar settings*, *Colours*, *Custom*: start from a ready one and change the colours of bubbles,
  text, accent and edges, in both styles (`theme = "custom"` and `[look.colours]`; an empty colour follows Plasma). *Frame* puts a carved moulding of gold and
  walnut around them instead of a thin line (`trim`); it follows every shape, and the theme *Guild Hall* comes with it.
  *Bar settings*, *Edge lights…* (`edge_lights` under `[look]`), with any colours, runs a pattern around each island: `flow`, `chase`, `cycle`, `rainbow`, `breathe`, `sparkle`, `gradient`, `pulse`, `theater`, `scanner`, `meteor`, `comet`, `sinelon`, `ripple`, `bpm` or `fire`; `edge_speed` sets how fast, and Off leaves the theme's edge. They move about 30 times a second however fast the screen is, and only the edges are painted again for it;
- apps start in a systemd scope of their own, so restarting the bar never takes them with it;
- the dock style, after cupertino-dock: magnification by a sine field around the pointer, launch bounce, names
  over the icons, Launchpad, folders and the Trash behind a separator, the separator dragged to resize;
- the pill: a greeting, or the music with its cover (fetched once into `~/.cache/betterbottombar/art`), play/pause on
  click, next and previous on scroll;
- apps: pins and running windows grouped by app, the dot for open, active and asking for attention; a click
  starts, raises, cycles or minimises, a middle click opens a new window; icons grow under the pointer, give way
  when pressed and bounce from a launch until the window is there (`bounce` under `[dock]` turns it off in both styles).
  *Bar settings*, *Magnified icons* (`magnified` under `[bar]`) sets how large they grow, from 100% to 200%; the usual is 124%;
- Shift over an app's icon: pictures of its windows; a click goes to one, its cross closes it (the pictures are taken
  when it opens, and only once `--install` has written the `.desktop` file KWin asks for);
- *Bar settings*, *See open windows* (`watch_windows` under `[bar]`), turned off, keeps the bar from knowing which windows
  are open: it then shows pinned apps only, and takes no pictures of windows;
- the start button's logo: right-click it, *Change logo*, for the system's, any installed icon or a picture of yours;
- *Add or remove apps…* in the bar settings pins any installed app; a new one is known as soon as it is installed;
- the pill grows with the track title and artist, and the apps island grows and shrinks with how many apps there are;
- when the bar is full, icons move closer together, then closed pins make room for open apps, and ⋯ lists what there was no room for;
- *Bar settings*, *Stack apps in two rows when they do not fit* (`two_rows` under `[bar]`) keeps more apps on the bar by making the apps island double-high; off unless you turn it on;
- right-click menus: an app's windows, its own actions, pin and close (holding Alt: force quit); power on the Start mark; the music on the
  pill; and the bar's settings everywhere: sizes, gaps, shapes, glass, which islands show and in what order (or drag an island sideways), style, colours;
- islands slide aside on springs when one changes width;
- every screen or only those you tick under Monitors in the settings menu (if none of them is connected, the bar
  takes another, so it is never lost); integer-scaled screens, the calm style and the three speeds, no movement when
  Plasma's animation speed is set to instant.

## Tests

`tests/nested.sh OUTDIR tests/scenarios/NAME.txt` clicks through a scenario in an invisible KWin session with its own
config, runtime folder and D-Bus, and saves screenshots. `SEED=tests/seed-plugins.sh` adds plugins, with a stand-in for
Home Assistant; `SEED=tests/seed-protect.sh` one for UniFi Protect. `cargo test -p bbb-plugins` tries the sandbox, a stand-in for Discord and a marketplace list. `BIN=` picks another binary, `W= H= OUTPUTS= SCALE= STYLE=` the setup.

## Not yet

A home panel, quick settings, a clipboard list, plugins in the dock style, Alt+Tab, moving window previews, auto-hide, a
settings window, the top edge, fractional scaling at full sharpness, and drag to reorder. KWin offers what they need
(`zkde_screencast_unstable_v1` for previews, `ext_data_control_v1` for the clipboard, `kde_screen_edge_manager_v1` for hiding).
