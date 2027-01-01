# For nested.sh: more pins than there is room for, most of them not open.
pins=$(cd /usr/share/applications; grep -L "NoDisplay=true" org.kde.*.desktop | grep -v "kcalc\|kwrite" | head -${PINS:-28} | sed 's/.desktop$//; s/.*/"&"/' | paste -sd,)
sed -i "s/^pins = .*/pins = [$pins]/" "$out/config/betterbottombar/config.toml"
