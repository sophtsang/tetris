#!/usr/bin/env bash
# Builds the binaries on the first client VM and copies them to the server VM
# and every other client VM.
#
# The build runs on a client because the clients are Debian 12 (glibc 2.36)
# while the server may be newer (the existing server VM is Debian 13): a
# binary built against an older glibc runs on a newer one, not the other way
# around. At run time every VM still uses its own glibc and allocator.
set -euo pipefail
cd "$(dirname "$0")"
source ./config.sh

build_vm="${CLIENT_VMS[0]}"
repo=$(cd .. && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

tar -C "$repo" -czf "$tmp/src.tgz" Cargo.toml Cargo.lock src resources gce
gc compute scp --zone "$ZONE" "$tmp/src.tgz" "$build_vm:src.tgz"
vm_ssh "$build_vm" "
    set -e
    until command -v pidstat >/dev/null; do echo 'waiting for tune.sh to finish...'; sleep 5; done
    mkdir -p $REMOTE_DIR && tar -C $REMOTE_DIR -xzf src.tgz
    if ! [ -x ~/.cargo/bin/cargo ]; then
        curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
    fi
    cd $REMOTE_DIR && ~/.cargo/bin/cargo build --release --bins
    tar -czf ~/bins.tgz -C target/release tetris-server tetris-client load-generator
"

gc compute scp --zone "$ZONE" "$build_vm:bins.tgz" "$tmp/bins.tgz"
for vm in "$SERVER_VM" "${CLIENT_VMS[@]:1}"; do
    gc compute scp --zone "$ZONE" "$tmp/bins.tgz" "$tmp/src.tgz" "$vm:"
    vm_ssh "$vm" "mkdir -p $REMOTE_DIR && tar -C $REMOTE_DIR -xzf src.tgz \
        && mkdir -p $REMOTE_DIR/target/release && tar -C $REMOTE_DIR/target/release -xzf bins.tgz"
done
vm_ssh "$SERVER_VM" "$REMOTE_DIR/target/release/tetris-server --help >/dev/null && echo 'server binary runs on $SERVER_VM'"
echo "Deployed to $SERVER_VM ${CLIENT_VMS[*]}"
