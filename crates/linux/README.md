# BetterBottomBar on Linux

A bar of glass islands with plugins, on **KDE Plasma 6 under Wayland**. It is a fork of
[Smooth](https://github.com/fursonek/smooth) by fursonek (GPL-3.0), a shell for Windows, and has its sizes, colours and
springs; the parts that had no Windows in them (`core`, `motion`, `shapes`) are shared.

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

Settings live in `~/.config/betterbottombar/config.toml`; those of an earlier `~/.config/smooth` are copied the first time.
`BBB_DEBUG=1` prints how long each screen takes to draw.

## Plugins

Right-click the bar, *Bar settings*, *Plugins*. The marketplace has Home Assistant, Discord, Shortcuts, Batteries, Power
profile and Weather, and whatever the lists under `[plugins] lists` in the config offer. Before one is turned on it says
what it will be able to do. It sits in a bubble of its own or inside another (its settings, *Place*).

A plugin is a folder with a `plugin.toml` and a `main.js`, in `~/.local/share/betterbottombar/plugins`. It runs in a
JavaScript engine that has neither files nor network of its own; all it can do goes through `bar`, checked against the
permissions it was given. A plugin allowed to run any program (`run = ["*"]`, as Shortcuts is) can do whatever you can.
The whole interface is in [GUIDE.md](../plugins/GUIDE.md), also `betterbottombar plugin guide`.

*Make one with AI* asks what it should do, makes a folder with that guide in it and opens `claude`, `codex` or `gemini`
there, whichever is installed. The plugin starts again whenever its files change.

Settings of plugins, tokens among them, are kept in `~/.config/betterbottombar/plugins.json`, readable only by you but
not encrypted.

## How it maps

| Windows | Linux |
|---|---|
| a window pair per screen, DirectComposition visuals | one `wlr-layer-shell` surface per screen, painted with tiny-skia into shared memory |
| live backdrop brush | KWin's blur behind the islands (`ext-background-effect-v1`), traced around their outlines |
| springs run by the compositor | the same springs (`motion`), sampled on frame callbacks only while something moves |
| EnumWindows and the shell hook | `org_kde_plasma_window_management` |
| GlobalSystemMediaTransportControls | MPRIS on the session bus, woken by its signals |
| PDH and GetSystemTimes | `/proc/stat`, `/proc/meminfo`, `/proc/net/dev`, `statvfs` |
| Start | Plasma's own launcher (`activateLauncherMenu`), else KRunner |
| pins | `bar.pins` in the config; on first run the ones from cupertino-dock |

Measured on a Ryzen 7 5800X with four 1440p screens: first frame 85 ms after starting, about 2 ms to draw a
screen, 0.7 % of one core while music plays and nothing is touched, 25 MB resident.

## What works

- the islands: disks, memory, processor with its chart, network, volume (click mutes, scroll changes it), date and
  time, the pill, apps;
- resizing by hand, in 5 % steps, kept when you let go: drag an island up or down to size just that one; in a
  gap between two (the pointer turns into arrows) drag sideways for more or less space, up or down for everything;
- the shape of the bubbles, all of them or one at a time: *Bar settings*, *Shape of the bubbles* (`shape`, `shapes` and
  `corner` under `[bar]`; islands style only). Slanted ones nest into each other;
- a theme of your own: *Bar settings*, *Colours*, *Custom*: start from a ready one and change the colours of bubbles,
  text, accent and edges, in both styles (`theme = "custom"` and `[look.colours]`; an empty colour follows Plasma). *Frame* puts a carved moulding of gold and
  walnut around them instead of a thin line (`trim`); it follows every shape, and the theme *Guild Hall* comes with it;
- apps start in a systemd scope of their own, so restarting the bar never takes them with it;
- the dock style, after cupertino-dock: magnification by a sine field around the pointer, launch bounce, names
  over the icons, Launchpad, folders and the Trash behind a separator, the separator dragged to resize;
- the pill: a greeting, or the music with its cover (fetched once into `~/.cache/betterbottombar/art`), play/pause on
  click, next and previous on scroll;
- apps: pins and running windows grouped by app, the dot for open, active and asking for attention; a click
  starts, raises, cycles or minimises, a middle click opens a new window; icons grow under the pointer, give way
  when pressed and bounce from a launch until the window is there (`bounce` under `[dock]` turns it off in both styles);
- Shift over an app's icon: pictures of its windows; a click goes to one, its cross closes it (the pictures are taken
  when it opens, and only once `--install` has written the `.desktop` file KWin asks for);
- the start button's logo: right-click it, *Change logo*, for the system's, any installed icon or a picture of yours;
- right-click menus: an app's windows, its own actions, pin and close (holding Alt: force quit); power on the Start mark; the music on the
  pill; and the bar's settings everywhere: sizes, gaps, shapes, glass, which islands show and in what order, style, colours;
- islands slide aside on springs when one changes width;
- every screen or only those you tick under Monitors in the settings menu (if none of them is connected, the bar
  takes another, so it is never lost); integer-scaled screens, the calm style and the three speeds, no movement when
  Plasma's animation speed is set to instant.

## Tests

`tests/nested.sh OUTDIR tests/scenarios/NAME.txt` clicks through a scenario in an invisible KWin session with its own
config, runtime folder and D-Bus, and saves screenshots. `SEED=tests/seed-plugins.sh` adds plugins, with a stand-in for
Home Assistant. `cargo test -p bbb-plugins` tries the sandbox, a stand-in for Discord and a marketplace list. `BIN=` picks another binary, `W= H= OUTPUTS= SCALE= STYLE=` the setup.

## Not yet

The home panel, quick settings, the clipboard list, screenshots in the pill, plugins on Windows and macOS, plugins in the dock style, Alt+Tab, moving window previews,
the AI-limit, GitHub, screen-time and wallpaper islands, notifications, auto-hide, the settings
window, Polish on Linux, the top edge, fractional scaling at full sharpness, and drag to reorder. KWin offers what they need (`zkde_screencast_unstable_v1` for
previews, `ext_data_control_v1` for the clipboard, `kde_screen_edge_manager_v1` for hiding), so they are work, not
walls.
