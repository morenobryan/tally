#!/usr/bin/env bash
# Drives the release app through a few minutes of constant interaction on a
# throwaway history vault and samples its memory. See docs/qa/perf-soak.md.
#
#   scripts/perf-soak-app.sh <label> <tasks> <rounds>
#   scripts/perf-soak-app.sh 10k 10000 25
#
# Needs a release build first (scripts/build-ffi.sh, then
# swift build -c release --package-path apps/macos/App). The vault lives in
# build/v<label> (short on purpose: the app's MCP socket sits beside it and
# Unix socket paths stop at 104 bytes); results go to build/perf-<label>/:
#   app.log        per-round and per-key main-thread latency (list-bench lines)
#   footprint.csv  phys_footprint and dirty malloc every 10 s
#   vmmap-*.txt    vmmap --summary at the start and the end
#   leaks.txt      leaks(1) at the end
#
# The autopilot activates the app and posts keys to it alone, so the run
# takes the foreground: leave the Mac alone while it runs. ROUND=<steps>
# replaces the default round (see ListBench.swift for the step grammar).
set -uo pipefail
cd "$(dirname "$0")/.."

label=${1:?label}
tasks=${2:?task count}
rounds=${3:?rounds}
app=apps/macos/App/.build/release/Tally
vault="$PWD/build/v$label"
out="$PWD/build/perf-$label"
[[ -x $app ]] || { echo "perf-soak-app: build the release app first" >&2; exit 2; }
rm -rf "$vault" "$out"
mkdir -p "$out"

# One round: browse, complete, undo/redo, snooze, start, priorities, search,
# filters, triage, Day (blocks, tasks, other dates), Focus, Waiting, details,
# and a capture from the composer.
round="${ROUND:-do:all,10xdown,3xup,2xj,k,return,do:undo,do:redo,do:undo,down,s,do:undo,down,space,do:undo,2,3,cmdk,type:review_the,esc,do:today,5xdown,do:inbox,3xdown,do:triage,2xdown,do:triage,do:day,3xdown,2xj,right,right,left,left,do:focus,esc,do:waiting,2xj,k,do:all,dclick:3,wait:500,esc,wait:300,n,type:soak_capture,return,esc}"
keys="wait:2000"
for i in $(seq 1 "$rounds"); do keys="$keys,time:on,$round,time:off:r$i"; done

TALLY_DEV_VAULT_DIR=$vault TALLY_DEV_SEED=$tasks TALLY_DEV_SEED_HISTORY=1 TALLY_DEV_HOTKEY=none \
TALLY_REDUCE_MOTION=1 TALLY_LIST_KEEP_OPEN=1 TALLY_LIST_KEYS=$keys \
    "$app" > "$out/app.log" 2>&1 &
pid=$!
start=$(date +%s)
sleep 3
vmmap --summary "$pid" > "$out/vmmap-start.txt" 2>&1
echo "elapsed_s,footprint,malloc_dirty_kb" > "$out/footprint.csv"
while kill -0 "$pid" 2>/dev/null; do
    fp=$(footprint "$pid" 2>/dev/null)
    total=$(sed -n 's/.*Footprint: \([0-9.]* [KMG]B\).*/\1/p' <<< "$fp" | head -1)
    malloc=$(awk '/ Malloc / && !/Metadata/ { v=$1; u=$2; if (u=="MB") v*=1024; else if (u=="GB") v*=1048576; else if (u=="B") v/=1024; s+=v } END { printf "%.0f", s }' <<< "$fp")
    echo "$(( $(date +%s) - start )),$total,$malloc" >> "$out/footprint.csv"
    grep -q "list-pilot done" "$out/app.log" && break
    sleep 10
done
vmmap --summary "$pid" > "$out/vmmap-end.txt" 2>&1
leaks "$pid" > "$out/leaks.txt" 2>&1
kill -TERM "$pid" 2>/dev/null
sleep 2
kill -KILL "$pid" 2>/dev/null
grep "list-bench" "$out/app.log" | grep -v " r[0-9]* "
tail -n 3 "$out/footprint.csv"
grep -m1 "leaks for" "$out/leaks.txt"
