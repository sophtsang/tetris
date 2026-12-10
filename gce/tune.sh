#!/usr/bin/env bash
# Runs as the VM startup script (as root, on every boot). Raises the Linux
# limits that thousands of threads and connections hit long before the CPU
# does, and installs the measurement tools.
set -eu

# Open files: one per connection.
sysctl -w fs.file-max=2097152
sysctl -w fs.nr_open=2097152
cat > /etc/security/limits.d/90-tetris.conf <<'LIMITS'
* soft nofile 1048576
* hard nofile 1048576
LIMITS

# Threads: each one uses a pid and a couple of memory maps (stack + guard).
sysctl -w kernel.pid_max=4194304
sysctl -w kernel.threads-max=4194304
sysctl -w vm.max_map_count=1048576
# systemd caps the tasks (threads) of every ssh session's user slice.
mkdir -p /etc/systemd/system/user-.slice.d
cat > /etc/systemd/system/user-.slice.d/90-tetris.conf <<'SLICE'
[Slice]
TasksMax=infinity
SLICE
systemctl daemon-reload

# Connections: clients need many ephemeral ports to one server ip:port, and
# the server needs room for bursts of new connections.
sysctl -w net.ipv4.ip_local_port_range="1024 65535"
sysctl -w net.core.somaxconn=65535
sysctl -w net.ipv4.tcp_max_syn_backlog=65535

if ! command -v pidstat >/dev/null; then
    apt-get update -y
    apt-get install -y sysstat build-essential
fi
