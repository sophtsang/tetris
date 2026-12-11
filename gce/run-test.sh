#!/usr/bin/env bash
# Runs one Part 5 test and copies the results to ../results/<mode>-n<N>/.
#
# Usage: ./run-test.sh <mode> <N> <duration_secs> [extra load-generator args]
#   mode: threads | multi-process | async
#   N:    total bots, split evenly across the client VMs
# Example (short run to find the upper bound): ./run-test.sh threads 1000 120
# Example (real run):                         ./run-test.sh threads 1000 1800
set -euo pipefail
cd "$(dirname "$0")"
source ./config.sh

mode="$1"; n="$2"; duration="$3"; shift 3
name="$mode-n$n"
remote="results/$name"
server_ip=$(internal_ip "$SERVER_VM")
per_client=$(( (n + NUM_CLIENTS - 1) / NUM_CLIENTS ))

echo "== $name: $n bots over ${#CLIENT_VMS[@]} client VM(s), ${duration}s"

vm_ssh "$SERVER_VM" "
    cd $REMOTE_DIR
    [ -f $remote/measure.pid ] && kill \$(cat $remote/measure.pid) 2>/dev/null
    pkill -x tetris-server; sleep 1
    rm -rf $remote && mkdir -p $remote
    ulimit -n 1048576
    nohup target/release/tetris-server --mode $mode --port $PORT \
        --trace-dir $remote/traces --tick-stats $remote/ticks \
        --match-stats $remote/match-stats.csv \
        --leaderboard-file $remote/leaderboard.json \
        > $remote/server.log 2>&1 < /dev/null &
    sleep 1
    nohup gce/measure.sh $remote > /dev/null 2>&1 < /dev/null &
"

# nohup, so a dropped ssh session does not stop a 30-minute run
i=0
for vm in "${CLIENT_VMS[@]}"; do
    i=$((i + 1))
    vm_ssh "$vm" "
        pkill -x load-generator; pkill -x pidstat
        cd $REMOTE_DIR && rm -rf $remote && mkdir -p $remote
        ulimit -n 1048576
        nohup target/release/load-generator --server $server_ip:$PORT --n $per_client \
            --duration-secs $duration --prefix c$i $* \
            > $remote/load-c$i.csv 2> $remote/load-c$i.log < /dev/null &
        sleep 0.5
        nohup pidstat -h -u -r -C load-generator 1 \
            > $remote/load-c$i-cpu.txt 2>&1 < /dev/null &
    "
done

echo "Running; the generators exit once their last games finish."
for vm in "${CLIENT_VMS[@]}"; do
    while vm_ssh "$vm" "pgrep -x load-generator >/dev/null"; do
        vm_ssh "$vm" "tail -n 1 $REMOTE_DIR/$remote/load-c*[0-9].csv" 2>/dev/null || true
        sleep 30
    done
    vm_ssh "$vm" "pkill -x pidstat; true"
done

vm_ssh "$SERVER_VM" "
    cd $REMOTE_DIR
    kill \$(cat $remote/measure.pid) 2>/dev/null
    pkill -x pidstat; pkill -x tetris-server; true
"

local_dir="../results/$name"
mkdir -p "$local_dir"
# streamed rather than written next to the results, since a 30-minute run can fill most of the disk
vm_ssh "$SERVER_VM" "cd $REMOTE_DIR && tar -czf - $remote" > "$local_dir/server.tgz"
gzip -t "$local_dir/server.tgz"
vm_ssh "$SERVER_VM" "rm -rf $REMOTE_DIR/$remote"
for vm in "${CLIENT_VMS[@]}"; do
    gc compute scp --zone "$ZONE" "$vm:$REMOTE_DIR/$remote/load-*" "$local_dir/"
done
echo "Results in results/$name"
