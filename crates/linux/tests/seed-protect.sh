# For nested.sh: UniFi Protect against fake-protect.py, turned on but its certificate not yet trusted.
# `kdialog` answers every question with yes and writes down what it was asked.
port=${PORT:-18143}
rm -rf "$out/protect" "$out/kdialog.args"; mkdir -p "$out/protect"
python3 -I "$here/fake-protect.py" "$port" "$out/protect" > "$out/protect.err" 2>&1 & trap "kill $! 2>/dev/null" EXIT
for _ in $(seq 100); do [ -e "$out/protect/ready" ] && break; sleep 0.1; done
mkdir -p "$out/data/betterbottombar/plugins"; rm -rf "$out/data/betterbottombar/data"
cp -r "$root/plugins/unifi-protect" "$out/data/betterbottombar/plugins/"
cat > "$out/config/betterbottombar/plugins.json" <<J
{ "unifi-protect": { "on": true, "from": "built-in", "allowed": { "network": ["setting:url"], "open": true }, "settings": { "url": "127.0.0.1:$port", "key": "${KEY:-secret}" } } }
J
printf '#!/bin/sh\necho "$@" >> "%s/kdialog.args"\n' "$out" > "$out/bin/kdialog"; chmod +x "$out/bin/kdialog"; export PATH="$out/bin:$PATH"
sed -i 's/^\[bar\]$/[bar]\norder = ["disk", "memory", "status", "pill", "apps", "plugin:unifi-protect"]/' "$out/config/betterbottombar/config.toml"
