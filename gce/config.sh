#!/usr/bin/env bash
# Shared settings for the gce/ scripts. Override any of these in the
# environment, e.g. `PROJECT=my-project NUM_CLIENTS=3 ./create.sh`.

PROJECT="${PROJECT:-$(gcloud config get-value project 2>/dev/null)}"
ZONE="${ZONE:-us-central1-a}"
REGION="${ZONE%-*}"

MACHINE_TYPE="${MACHINE_TYPE:-c4d-highcpu-2}"
NETWORK="${NETWORK:-tetris-net}"
SUBNET="${SUBNET:-tetris-subnet}"
SUBNET_RANGE="${SUBNET_RANGE:-10.10.0.0/24}"

SERVER_VM="${SERVER_VM:-tetris-server}"
NUM_CLIENTS="${NUM_CLIENTS:-1}"
CLIENT_VMS=()
for i in $(seq 1 "$NUM_CLIENTS"); do CLIENT_VMS+=("tetris-client-$i"); done

PORT="${PORT:-4414}"
REMOTE_DIR="tetris"

if [[ -z "$PROJECT" ]]; then
    echo "No project set: run 'gcloud config set project <id>' or set PROJECT." >&2
    exit 1
fi

gc() { gcloud --project "$PROJECT" "$@"; }
vm_ssh() { local vm="$1"; shift; gc compute ssh "$vm" --zone "$ZONE" --command "$*"; }
internal_ip() {
    gc compute instances describe "$1" --zone "$ZONE" \
        --format='get(networkInterfaces[0].networkIP)'
}
