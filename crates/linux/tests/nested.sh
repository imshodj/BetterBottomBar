#!/bin/bash
# Runs the bar in an invisible KWin session of its own and replays real clicks from a scenario.
# Usage: nested.sh OUTDIR SCENARIO    ("shot NAME" in a scenario saves OUTDIR/NAME.png)
# Config, runtime folder and D-Bus are private, so the desktop, its bar and its volume are left alone.
# SEED= names a script that prepares more, such as plugins (seed-plugins.sh).
# drive.c and fake-input.xml come from cupertino-dock (GPL-3.0-or-later).
set -e
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../../.." && pwd)
out=$(realpath -m "$1"); scenario=$(realpath "$2")
mkdir -p "$out/bin" "$out/config/betterbottombar" "$out/run" "$out/data"; chmod 700 "$out/run"
wayland-scanner client-header "$here/fake-input.xml" "$out/bin/fake-input.h"
wayland-scanner private-code "$here/fake-input.xml" "$out/bin/fake-input.c"
cc -I"$out/bin" "$here/drive.c" "$out/bin/fake-input.c" -lwayland-client -lm -o "$out/bin/drive"
cp ~/.config/kdeglobals "$out/config/" 2>/dev/null || true
cat > "$out/config/betterbottombar/config.toml" <<C
[look]
scale = ${SCALE:-1.0}
[bar]
style = "${STYLE:-islands}"
pins = ["org.kde.kcalc", "org.kde.dolphin", "org.kde.konsole"]
[dock]
tile = 47
C
[ -n "$SEED" ] && . "$SEED"
sed -E "s#^shot (.*)#run spectacle -b -n -f -o '$out/\1.png' >/dev/null 2>\&1#" "$scenario" > "$out/scenario"
cat > "$out/session.sh" <<S
#!/bin/bash
sleep 0.5
BBB_DEBUG=1 "${BIN:-$root/target/release/betterbottombar}" > "$out/bar.log" 2>&1 &
bar=\$!
sleep 2
"$out/bin/drive" < "$out/scenario" > "$out/drive.log" 2>&1
kill -0 \$bar 2>/dev/null && echo "bar: still running" > "$out/alive" || echo "bar: GONE" > "$out/alive"
kill \$bar 2>/dev/null
S
chmod +x "$out/session.sh"
export OUT="$out" TESTS="$here" BIN="${BIN:-$root/target/release/betterbottombar}" XDG_CONFIG_HOME="$out/config" XDG_RUNTIME_DIR="$out/run" XDG_DATA_HOME="$out/data"
export KWIN_WAYLAND_NO_PERMISSION_CHECKS=1 KWIN_SCREENSHOT_NO_PERMISSION_CHECKS=1
export XDG_CURRENT_DESKTOP=KDE QT_QPA_PLATFORMTHEME=kde QT_QPA_PLATFORM=wayland
unset DISPLAY WAYLAND_DISPLAY
timeout "${LIMIT:-50}" dbus-run-session kwin_wayland --virtual --width "${W:-1920}" --height "${H:-1080}" --output-count "${OUTPUTS:-1}" --no-lockscreen \
    --no-global-shortcuts --socket "wl-bar" --exit-with-session "$out/session.sh" > "$out/kwin.log" 2>&1 || true
cat "$out/alive" 2>/dev/null || echo "session did not finish"
grep -v 'drawn in' "$out/bar.log" | head -20
