#!/usr/bin/env bash
# Creates the Part 5 testbed: one server VM and NUM_CLIENTS client VMs, all on
# one subnet in ZONE. If SERVER_VM already exists, it is reused as the server
# and the clients are created on its subnet; otherwise a new network and
# subnet are made. It costs credits until the VMs are stopped or deleted
# (see ./stop.sh and ./delete.sh).
set -euo pipefail
cd "$(dirname "$0")"
source ./config.sh

echo "Project $PROJECT, zone $ZONE, server $SERVER_VM, ${#CLIENT_VMS[@]} client(s)"

if ! gc compute machine-types describe "$MACHINE_TYPE" --zone "$ZONE" >/dev/null 2>&1; then
    echo "$MACHINE_TYPE is not offered in $ZONE. Zones that have it:" >&2
    gc compute machine-types list --filter="name=$MACHINE_TYPE" --format='value(zone)' >&2
    exit 1
fi

create_vm() {
    # C4D only supports Hyperdisk boot disks.
    gc compute instances create "$1" --zone "$ZONE" \
        --machine-type "$MACHINE_TYPE" \
        --subnet "$SUBNET_URL" \
        --image-family debian-12 --image-project debian-cloud \
        --boot-disk-type hyperdisk-balanced --boot-disk-size 20GB \
        --metadata-from-file startup-script=tune.sh
}

if gc compute instances describe "$SERVER_VM" --zone "$ZONE" >/dev/null 2>&1; then
    SUBNET_URL=$(gc compute instances describe "$SERVER_VM" --zone "$ZONE" \
        --format='get(networkInterfaces[0].subnetwork)')
    NETWORK_URL=$(gc compute instances describe "$SERVER_VM" --zone "$ZONE" \
        --format='get(networkInterfaces[0].network)')
    server_type=$(gc compute instances describe "$SERVER_VM" --zone "$ZONE" \
        --format='get(machineType)')
    echo "Reusing $SERVER_VM on subnet ${SUBNET_URL##*/} (${server_type##*/})"
    if [[ "${server_type##*/}" != "$MACHINE_TYPE" ]]; then
        echo "WARNING: the spec asks for $MACHINE_TYPE for the server and clients." >&2
    fi
    if [[ "$(gc compute instances describe "$SERVER_VM" --zone "$ZONE" --format='get(status)')" != RUNNING ]]; then
        gc compute instances start "$SERVER_VM" --zone "$ZONE"
    fi
    gc compute instances add-metadata "$SERVER_VM" --zone "$ZONE" \
        --metadata-from-file startup-script=tune.sh
    until vm_ssh "$SERVER_VM" true 2>/dev/null; do sleep 5; done
    vm_ssh "$SERVER_VM" "sudo bash -s" < tune.sh
else
    gc compute networks describe "$NETWORK" >/dev/null 2>&1 ||
        gc compute networks create "$NETWORK" --subnet-mode=custom
    gc compute networks subnets describe "$SUBNET" --region "$REGION" >/dev/null 2>&1 ||
        gc compute networks subnets create "$SUBNET" --network "$NETWORK" \
            --region "$REGION" --range "$SUBNET_RANGE"
    NETWORK_URL="$NETWORK"
    SUBNET_URL=$(gc compute networks subnets describe "$SUBNET" --region "$REGION" \
        --format='get(selfLink)')
    create_vm "$SERVER_VM"
fi

subnet_range=$(gc compute networks subnets describe "${SUBNET_URL##*/}" --region "$REGION" \
    --format='get(ipCidrRange)')
network="${NETWORK_URL##*/}"

gc compute firewall-rules describe "$network-tetris-internal" >/dev/null 2>&1 ||
    gc compute firewall-rules create "$network-tetris-internal" --network "$network" \
        --allow tcp,udp,icmp --source-ranges "$subnet_range"
gc compute firewall-rules describe "$network-tetris-ssh" >/dev/null 2>&1 ||
    gc compute firewall-rules create "$network-tetris-ssh" --network "$network" \
        --allow tcp:22 --source-ranges 0.0.0.0/0

for vm in "${CLIENT_VMS[@]}"; do
    if gc compute instances describe "$vm" --zone "$ZONE" >/dev/null 2>&1; then
        echo "$vm already exists"
    else
        create_vm "$vm"
    fi
done

echo
echo "Waiting for the VMs to accept ssh..."
for vm in "$SERVER_VM" "${CLIENT_VMS[@]}"; do
    until vm_ssh "$vm" true 2>/dev/null; do sleep 5; done
done

server_ip=$(internal_ip "$SERVER_VM")
echo "Server internal IP: $server_ip. Ping from each client (RTT should be < 1 ms):"
for vm in "${CLIENT_VMS[@]}"; do
    vm_ssh "$vm" "ping -c 10 $server_ip | tail -1"
done
echo "Next: ./deploy.sh"
