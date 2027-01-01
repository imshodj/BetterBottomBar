# For nested.sh: a calculator whose window takes SLOW seconds to come.
mkdir -p "$out/data/applications"
sed "s#^Exec=.*#Exec=sh -c 'sleep ${SLOW:-2}; exec kcalc'#; /^DBusActivatable/d" /usr/share/applications/org.kde.kcalc.desktop > "$out/data/applications/org.kde.kcalc.desktop"
