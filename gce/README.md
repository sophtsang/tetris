# Part 5 testbed on Google Cloud

Scripts to create the VMs, deploy the binaries, and run one load test at a
time. Everything runs from your laptop with `gcloud`; results land in
`results/<mode>-n<N>/`.

## One-time setup

1. `gcloud auth login` and `gcloud config set project <your-project-id>`.
2. The first `gcloud compute ssh` asks to create an ssh key. Accept it.
3. Create the VMs: one server and `NUM_CLIENTS` clients, all `c4d-highcpu-2`
   Debian 12 VMs on one subnet in one zone:

   ```
   NUM_CLIENTS=1 ZONE=us-central1-a gce/create.sh
   ```

   To reuse a VM you already have as the server, name it with `SERVER_VM`.
   The clients are then created on its subnet, and `tune.sh` is run on it:

   ```
   export PROJECT=<project> ZONE=<its zone> SERVER_VM=<its name> NUM_CLIENTS=1
   gce/create.sh
   ```

   If C4D is not offered in that zone, the script lists the zones that have
   it. At the end it prints the ping from each client to the server: the RTT
   should be below 1 ms. Write the zone down for the report.

   On every boot the VMs run `gce/tune.sh`, which raises the open-file,
   thread and port limits that thousands of connections hit first, and
   installs `pidstat`.
4. Build on the first client VM and copy the binaries to the server and the
   other clients (the clients have the oldest glibc, so the binaries run
   everywhere):

   ```
   gce/deploy.sh
   ```

   Rerun it after every code change.

Pass the same `NUM_CLIENTS` and `ZONE` to every script (or export them).

## Running a test

```
gce/run-test.sh threads 1000 120      # mode, total bots, seconds
```

Bots are split evenly across the client VMs. Extra arguments go to
`load-generator`, e.g. `--bots good-bot`.

Finding the upper bound: run short tests (60 to 120 s) at N = 10, 100, 500,
1000, 2000, ... until tick lateness or memory blows up, then double that N.
The real runs need at least 1800 s.

## Results

`results/<mode>-n<N>/`:

| File | Contents |
|---|---|
| `server.tgz` → `memory.csv` | every second: `time_s,processes,threads,rss_kb,pss_kb`, summed over every `tetris-server` process (summed PSS is the fair total for multi-process mode) |
| `server.tgz` → `cpu.txt` | `pidstat -u -r -C tetris-server 1` |
| `server.tgz` → `ticks/` | one `--tick-stats` file per game |
| `server.tgz` → `match-stats.csv` | `time_s,queue_us_p0,queue_us_p1,fun` per match |
| `server.tgz` → `traces/`, `leaderboard.json`, `server.log` | |
| `load-c<i>.csv` | the load generator's CSV: states, active %, games, errors |

## Analysis

```
python3 gce/analyze.py results
```

Writes `results/summary.csv` (one row per run: tick interval and lateness
percentiles, peak memory, CPU, queue time percentiles, mean fun, active %,
client errors) and graphs of each against N, one line per mode, in
`results/plots/`.

## Saving credits

- `gce/stop.sh` when you are not testing; `gce/start.sh` to resume.
- `gce/delete.sh` when the project is done. It deletes the client VMs only;
  add `DELETE_SERVER=1` to delete the server VM too.
