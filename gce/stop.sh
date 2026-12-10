#!/usr/bin/env bash
# Stops every testbed VM (no compute charges while stopped; disks still bill).
set -euo pipefail
cd "$(dirname "$0")"
source ./config.sh
gc compute instances stop "$SERVER_VM" "${CLIENT_VMS[@]}" --zone "$ZONE"
