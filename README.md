# BetterBottomBar

A bar of glass bubbles for **KDE Plasma 6 on Wayland**, with plugins, themes and shapes of your own.

![The bar in four themes and shapes](docs/images/betterbottombar.png)

- apps, music, clock, volume, processor, memory, disks and network, each in a bubble you can resize, move and reshape;
- plugins with a marketplace: Home Assistant, UniFi Protect cameras, Discord, Shortcuts, Batteries, Power profile, Weather, or one you write (or have an AI write);
- nine shapes, ready-made themes, your own colours, and a carved frame of gold and walnut;
- a dock style with magnifying icons, window previews, launch bounce, any monitors you like.

You need [Rust](https://rustup.rs) and a C compiler:

```
git clone https://github.com/imshodj/BetterBottomBar
cd BetterBottomBar
cargo linux
./target/release/betterbottombar --try       # beside your panels, to have a look
./target/release/betterbottombar --install   # copies it to ~/.local/bin and starts it with Plasma
```

Right-click the bar for everything else. [crates/linux/README.md](crates/linux/README.md) has the details, and
[crates/plugins/GUIDE.md](crates/plugins/GUIDE.md) says how to write a plugin.

It is early, and has been used on one computer so far.

## The code

| | |
|---|---|
| [`crates/linux`](crates/linux) | the bar |
| [`crates/plugins`](crates/plugins) | the sandbox plugins run in, what each may do, and the marketplace |
| [`plugins`](plugins) | the plugins that come with it |
| [`crates/core`](crates/core) | settings and layout |
| [`crates/motion`](crates/motion) | springs |
| [`crates/shapes`](crates/shapes) | colours and rectangles |

`cargo test --workspace` runs the tests; [crates/linux/README.md](crates/linux/README.md#tests) tells how to try the bar in an
invisible session.

## Licence

[GNU GPL, version 3](LICENSE); `motion` and `shapes` also under MIT or Apache 2.0. Credits are in [NOTICE](NOTICE).
