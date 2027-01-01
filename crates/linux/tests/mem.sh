# Resident memory of the bar in this hidden session: mem.sh WORD
p=$(pgrep -f "^$BIN\$" | while read p; do grep -qz "XDG_RUNTIME_DIR=$XDG_RUNTIME_DIR" /proc/$p/environ && echo $p; done | head -1)
echo "$1 $(grep -E 'VmRSS|RssAnon|RssFile|RssShmem' /proc/$p/status | awk '{printf "%s %d MB  ", $1, $2/1024}')" >> $OUT/mem.log
