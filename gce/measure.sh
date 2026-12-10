#!/usr/bin/env bash
# Runs on the server VM next to tetris-server. Every second, appends to
# <out>/memory.csv the total memory of every tetris-server process:
#   time_s,processes,threads,rss_kb,pss_kb
# RSS counts shared pages once per process; PSS splits them between the
# processes sharing them, so summed PSS is the fair total for multi-process
# mode. Also records CPU with pidstat to <out>/cpu.txt.
#
# Usage: measure.sh <out-dir>
# Writes its pid to <out-dir>/measure.pid; stop it with kill "$(cat ...)".
set -u
out="$1"
mkdir -p "$out"
echo $$ > "$out/measure.pid"

pidstat -h -u -r -C tetris-server 1 > "$out/cpu.txt" &
pidstat_pid=$!
trap 'kill $pidstat_pid 2>/dev/null; exit 0' TERM INT

echo "time_s,processes,threads,rss_kb,pss_kb" > "$out/memory.csv"
start=$(date +%s)
while true; do
    procs=0; threads=0; rss=0; pss=0
    for pid in $(pgrep -x tetris-server); do
        [ -r "/proc/$pid/smaps_rollup" ] || continue
        procs=$((procs + 1))
        threads=$((threads + $(awk '/^Threads:/ {print $2}' "/proc/$pid/status" 2>/dev/null || echo 0)))
        read -r r p < <(awk '/^Rss:/ {r=$2} /^Pss:/ {p=$2} END {print r+0, p+0}' \
            "/proc/$pid/smaps_rollup" 2>/dev/null || echo "0 0")
        rss=$((rss + r)); pss=$((pss + p))
    done
    echo "$(( $(date +%s) - start )),$procs,$threads,$rss,$pss" >> "$out/memory.csv"
    sleep 1
done
