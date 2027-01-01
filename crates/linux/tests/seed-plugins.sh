# For nested.sh: Home Assistant (against fake-ha.py), batteries and shortcuts, installed and turned on.
port=${PORT:-18123}
python3 -I "$here/fake-ha.py" "$port" "$out/ha.log" & trap "kill $! 2>/dev/null" EXIT
mkdir -p "$out/data/betterbottombar/plugins" "$out/data/betterbottombar/data"
cp -r "$root"/plugins/{home-assistant,batteries,shortcuts} "$out/data/betterbottombar/plugins/"
cat > "$out/config/betterbottombar/plugins.json" <<J
{ "home-assistant": { "on": true, "from": "built-in", "allowed": { "network": ["setting:url"], "open": true }, "settings": { "url": "127.0.0.1:$port", "token": "${TOKEN:-secret}" } },
  "batteries": { "on": true, "from": "built-in", "allowed": { "battery": true, "notify": true } },
  "shortcuts": { "on": true, "from": "built-in", "allowed": { "run": ["*"], "open": true, "apps": true } } }
J
echo '{ "entities": ["light.desk", "switch.fan", "sensor.outside", "lock.front", "scene.movie"] }' > "$out/data/betterbottombar/data/home-assistant.json"
echo "{ \"buttons\": [ { \"kind\": \"app\", \"value\": \"org.kde.kcalc\", \"label\": \"KCalc\", \"icon\": \"\" }, { \"kind\": \"command\", \"value\": \"echo pressed >> $out/pressed\", \"label\": \"Test\", \"icon\": \"rocket-launch\" } ] }" > "$out/data/betterbottombar/data/shortcuts.json"
sed -i 's/^\[bar\]$/[bar]\norder = ["disk", "memory", "cpu", "status", "pill", "apps", "plugin:home-assistant", "plugin:shortcuts"]\ninside = { batteries = "status" }/' "$out/config/betterbottombar/config.toml"
# UNSET=1: Home Assistant without its address and token.
if [ -n "$UNSET" ]; then sed -i 's/"settings": { "url".*} },/"settings": {} },/' "$out/config/betterbottombar/plugins.json"; fi
