# P6 Document
**Members**: Cam Mazzacane (clm357), Utku Melemetci (um44), Sidharth Rao (smr353), Xueqing Tsang (xt73)

## 1. Design:

### [```tetris```](src/tetris/mod.rs)
The ```tetris``` module contains the Tetris code that was implemented in P5.

### [```client```](src/client.rs)
The ```client``` module contains logic for whatever ```tetris-client``` needs: a thin wrapper around the tetris bot which registers with a server, requests to play a game with another bot, and then plays the game for real over the network.

Ig replaces the P5 in-process harness with one that exchanges the bot's moves with the server over TCP.

### [```server```](src/server/mod.rs)
The ```server``` module contains logic for whatever ```tetris-server``` needs: a server which keeps track of registered bots (and their win/loss/tie/elo), matchmakes waiting bots against each other, runs every game session, and keeps a leaderboard.

The three concurrency paradigms are:
1) [```multi_process```](src/server/multi_process.rs)
2) [```multi_threaded```](src/server/threads.rs)
3) [```async_server```](src/server/async_server.rs)
and all three servers drive the same ```GameSession::tick()``` and share the same ```Leaderboard``` and ```Matchmaker```.

### [```load_generator```](src/bin/load-generator.rs)
The ```load_generator``` module contains logic for whatever ```load-generator``` needs: a load generator for part 5. It runs ```N``` bots concurrently against a server for a fixed duration, where each bot registers, queues, plays, waits a random delay, and queues again.

The workload is modeled as follows:
- Every bot is its own OS thread running the real bot through the real blocking ```Client```, and keeps one TCP connection for all its games.
- Bots start at uniformly random times within ```--ramp-secs```, so the server does not get ```N``` connections in the same instant.
- After each game, a bot is idle for an exponentially distributed time, which is memoryless, so arrivals back into the queue look like a Poisson process. Its mean is $active\_time \times \frac{1 - a}{a}$, where $active\_time$ is how long the bot just spent queuing and playing and $a$ is ```--active-target```. On average, each bot is then active a fraction $a$ of the time, regardless of how long the games turn out to be.
- At the end of ```--duration-secs```, bots stop queuing, and the generator exits once every game in progress has finished, so no game is cut off and counted as a disconnect.

The output is one CSV line every ```--report-secs``` on stdout: ```elapsed_s,idle,queued,playing,active_pct,bot_games,wins,losses,draws,errors```. A game between two of this generator's bots counts once for each bot.

The bots are chosen with ```--bots```, a comma separated list where each bot has an optional integer weight, and bot ```i``` plays the ```i```-th entry of the expanded list (modulo its length). For example, ```--bots random-bot:249,good-bot:1``` makes 1 bot in 250 a ```good-bot```. Besides ```good-bot``` and ```bad-bot```, we added ```random-bot``` as a load-testing bot: it plays uniformly random moves out of ```C W L R D E```, never hard drops, and does no search, so it costs almost no CPU. Without hard drops, a game between two ```random-bot```s lasts a median of $2848$ ticks (about $47 \ s$) before a player tops out. The reasoning behind this bot is detailed under Methodology.

### [```protocol```](src/protocol.rs)
The ```protocol``` module contains the transport and message protocol thing. Every message is one ASCII line ending in `\n`, with fields separated by a single space. Both the client and all three servers use only this module to read and write lines, so the format lives in one place.

### [```matchmaking```](src/matchmaking.rs)
The ```matchmaking``` module contains the matchmaking queue. 
_Part 5 requires something better than plain FIFO that balances queue time against "fun" (for example, match close Elo first and widen the allowed Elo gap the longer a bot waits)._

The algorithm is plain data with no locking, so all three servers can share it and wrap it in their own synchronization.

### [```leaderboard```](src/leaderboard.rs)
The ```leaderboard``` module contains registered bots and their records. Saved to disk so it survives restarts.

Both players' ratings change in one call (`record_result`), so a
`LEADERBOARD` request never sees one bot updated and the other not. Each server mode chooses how to protect this (mutex, single owner process, tokio lock or actor task).

### [```session```](src/session.rs)
The ```session``` module contains logic for one game between two players, independent of how it is scheduled.

All three servers drive the same `GameSession`: the threaded server from a thread, the multi-process server from a child process, the async server from a task. The session never touches a socket or the clock, so the ticklogic and the traces are identical in every mode.

### [```stats```](src/stats.rs)
The ```stats```  module contains measurements for Part 5. Nothing here writes to disk or stdout while a game runs: tick timestamps stay in memory and are written once the game ends.

In particular, the game's quality of service is approximated by the tick rate, queue times, and fun. ```TickRecorder``` records the wake-up time of every tick and provides support for the ```--tick-stats <dir>``` flag, which logs tick interval and lateness for every tick ```k >= 1```. ```MatchStats``` records the queue time of both players and the fun score of every match made.

## 2. Setup:
### Testbed
All Part 5 measurements are run on the Google Cloud Compute Engine, in project ```cs4114```, zone ```us-central1-c```. Both VMs are ```c4d-highcpu-2``` instances (2 vCPUs) on the same VPC subnet:
- Server VM: ```instance-20260918-192348``` (Debian 13, 3 GB memory, AMD Turin), internal IP ```10.0.0.2```.
- Client VM: ```tetris-client-1``` (Debian 12, 3 GB memory), internal IP ```10.0.0.3```.

The RTT from the client VM to the server VM, measured with ```ping -c 10 10.0.0.2```, is $0.194 \ ms$ on average ($0.125 \ ms$ min, $0.696 \ ms$ max), below the required $1.0 \ ms$. The largest ```N``` tested is $5000$ (see Results).

The testbed is created and driven from a laptop by the scripts in [```gce/```](gce/README.md):
- ```create.sh``` reuses the server VM and creates ```NUM_CLIENTS``` client VMs on its subnet, with firewall rules allowing all internal traffic.
- ```tune.sh``` runs on every boot of every VM. It raises the Linux limits that thousands of threads and connections hit long before the CPU does: open files (one per connection), ```kernel.pid_max```, ```kernel.threads-max``` and ```vm.max_map_count``` (each thread uses a pid and a stack mapping), systemd's ```TasksMax``` for ssh sessions, the ephemeral port range (each client VM opens thousands of connections to one server ```ip:port```), and the listen backlog. It also installs ```pidstat```.
- ```deploy.sh``` builds the binaries on the first client VM and copies them to the server VM and every other client VM. The build runs on the client because it has the older glibc (Debian 12, against the server's Debian 13), and a binary built against an older glibc runs on a newer one but not the other way around. At run time, each VM still uses its own glibc and allocator. We do not build a static musl binary locally, since musl's allocator is much slower under many threads and would skew the CPU and memory measurements.
- ```run-test.sh <mode> <N> <duration_secs>``` starts ```tetris-server --mode <mode>``` with ```--trace-dir```, ```--tick-stats``` and ```--match-stats```, starts ```measure.sh``` next to it, splits ```N``` bots evenly across the client VMs' ```load-generator```s, records each client VM's ```load-generator``` CPU with ```pidstat -C load-generator```, waits for every generator to finish, and copies all outputs to ```results/<mode>-n<N>/```.
- ```analyze.py``` summarizes every run into ```results/summary.csv``` and plots each metric against ```N```, one line per mode, in ```results/plots/```.

The same commands measure all three concurrency paradigms, as only ```--mode``` changes between them. For a paradigm's measurements to be complete, its server must:
1. Honor ```--tick-stats``` (via ```TickRecorder``` and ```write_game_files```), ```--trace-dir```, ```--leaderboard-file```, and ```--match-stats```, appending ```time_s,queue_us_p0,queue_us_p1,fun``` rows about once a second. The flags are shared through ```ServerArgs```, but each server writes its own outputs.
2. For multi-process, run every child process under the name ```tetris-server``` (for example by re-running ```std::env::current_exe()``` with ```--game-session```), since ```measure.sh``` and ```pidstat``` find the server's processes by that exact name.

### Running the measurements
With ```PROJECT```, ```ZONE```, ```SERVER_VM``` and ```NUM_CLIENTS``` exported, each paradigm is measured by:
1. ```gce/deploy.sh```, after any code change.
2. Short runs to find the upper bound of ```N```: ```gce/run-test.sh <mode> <N> 120 --bots random-bot:<w>,good-bot:1``` for $N = 500, 1000, 2000, 5000, 10000, \ldots$, until tick lateness, CPU, memory or client errors show the paradigm slowing down significantly. The upper bound is then double that ```N```. The weight ```<w>``` is chosen so that each client VM runs about 4 ```good-bot```s, e.g. ```random-bot:249,good-bot:1``` for $N = 1000$ on one client VM.
3. Real runs of ```1800``` seconds for every ```N``` up to the upper bound.
4. ```python3 gce/analyze.py results```.

If the client VM saturates first (client errors and an active fraction well below $80\%$ while the server still has CPU to spare), more client VMs are added by rerunning ```create.sh``` and ```deploy.sh``` with a larger ```NUM_CLIENTS```.

## 3. Methodology
### Workload: choice of load bots
Our first runs on the testbed used only ```good-bot```s. With just $N = 10$ ```good-bot```s, the client VM's ```load-generator``` used a mean of $161\%$ CPU out of $200\%$ (2 vCPUs), while the server used $0.3\%$. Every ```good-bot``` replans its moves with a parallel search, and 10 of them sharing 2 vCPUs often miss the $16.67 \ ms$ tick: their ```INPUT``` arrives after the server has ticked, so ```E``` is applied instead, as the protocol intends. When the applied action does not match its plan, the bot discards the plan and replans, which shows up in the traces as long ```RLRLRL...``` runs, and the bot tops out much sooner. We reproduced this on a laptop by pinning ```load-generator``` to 2 CPUs with ```taskset```:

| ```load-generator``` CPUs | Games | Median game length | Fraction of applied actions that are ```E``` |
|---|---|---|---|
| all 22 | 13 | 616 ticks | $0.2\%$ |
| 2 (same as a client VM) | 27 | 258 ticks | $24.6\%$ |

Thus, a client VM saturates at around a dozen ```good-bot```s, long before the server does, and ```good-bot```s alone cannot load the server enough to find its upper bound. However, the server's work per tick is the same regardless of which inputs the bots send: it ticks both games at 60 Hz, applies two actions and sends two ```FRAME```s. So we load the server mostly with the cheap ```random-bot```, and mix in about 4 ```good-bot```s per client VM so that Elo and fun are not completely flat. A ```random-bot``` game lasts about $47 \ s$, which keeps the rate of new matches realistic. We also simulated cheaper alternatives: a bot that only sends ```E``` lasts a median of $2545$ ticks, similar to ```random-bot```, while random moves including hard drops end a game in a median of $82$ ticks, which would turn the workload into mostly matchmaking churn.

With the mix ```random-bot:49,good-bot:1``` at $N = 200$ for $60 \ s$, the client VM's mean CPU dropped to $62\%$ (mostly the 4 ```good-bot```s), with no client errors, while the server used $3.5\%$ CPU and $12.7 \ MB$ of memory (summed PSS) with a p99 tick lateness of $0.05 \ ms$.

In short upper-bound runs (120 s), almost every bot is still active, since a game lasts about $47 \ s$ and few bots have finished a game and gone idle yet. This is a heavier load than the $80\%$ target, which is acceptable for finding the upper bound. The 30-minute runs settle at the $80\%$ target.

### Quality of service
For measurements of quality of service, we have our ```tick_interval``` value close to $T = \frac{1}{60} \ s = 16.67 \ ms$, but expected times are computed in nanoseconds. Rounding $T$ down to $16666 \ \mu s$ would add around $0.67 \ \mu s$ of fake lateness per tick, which accumulates to around $0.67 * k \ \mu s$ by tick ```k```, or around $12 \ ms$ by tick 18000 for a 5-minute game.

Each tick timestamp $t_k$ is taken with ```std::time::Instant```, which is monotonic and will not jump if the VM's clock gets adjusted. $t_k$ is recorded immediately after the tick loop's sleep wakes up, before draining the input slots or doing any other work for that tick. The tick loop sleeps until the absolute deadline $start + k \times T$ instead of sleeping $T$ after the previous tick, so one late tick does not push back every tick after it.

Tick timestamps are kept in memory via one ```Vec<u32>``` per game, which stores the offset of each tick from $t_0$ in microseconds. The ```Vec``` is preallocated with capacity ```max_game_ticks``` to prevent reallocation of memory mid-game. The choice of using a ```Vec``` over a histogram was due to the easy translation from ```Vec``` elements to per-tick lines format required by ```--tick-stats```. A ```u32``` holds about 71 minutes of offsets and is exceedingly capable of storing the offsets of a 5-minute game. Such offsets are pushed per tick into the ```Vec``` only if the ```--tick-stats``` flag is passed. Intervals and lateness are computed and written to disk only after the game ends.

At 4 bytes per tick, a full 18000-tick game uses around $72 \ KB$ for its tick offsets, which counts towards the server's own memory usage. Thus, memory measurements should be run without ```--tick-stats```, or account for this overhead.

### Sanity Check: Multi-Threaded Server
To check that the measurements work, we ran ```--tick-stats``` on a single game of two good-bots on the multi-threaded server with a 1200-tick limit. This was run on localhost on a laptop (WSL), not on the Google Cloud Compute Engine and not under load, so these values are not load results. The outputs are as follows:
- 1199 lines, as ```k``` starts at 1.
- Tick intervals ranged between $16.074$ to $17.349 \ ms$, and averaged $16.667 \ ms$, which is exactly the tick rate of $T = \frac{1}{60} \ s$. This reflects that there is no accumulated drift over the 1200 ticks of this test.
- Tick lateness ranged from $-23 \ \mu s$ to $725 \ \mu s$.

One noticeable measurement is the slightly negative lateness values, which could be attributed to the fact that lateness is measured from $t_0$, which itself was late, given that it was taken after the first sleep wakes up. A later tick that wakes up faster than tick 0 would be a few microseconds early and cause this negative lateness.

## 4. Results
### Upper-bound sweep: multi-threaded server
To find the upper bound of ```N``` for the multi-threaded server, we ran 120-second runs on the testbed (1 server VM, 1 client VM) with about 4 ```good-bot```s and the rest ```random-bot```s (```--bots random-bot:<N/4 - 1>,good-bot:1```). CPU is out of $200\%$ (2 vCPUs), memory is the server's peak summed PSS, and lateness is over every tick of every game in the run.

| $N$ | Server CPU mean / peak | Client CPU mean | Server memory | Server threads | p99 / max tick lateness | Ticks $> 1 \ ms$ late | Ticks $> 16.7 \ ms$ late | p99 queue time | Client errors |
|---|---|---|---|---|---|---|---|---|---|
| 200 | $3.5\%$ / $7\%$ | $62\%$ | $12.7 \ MB$ | 303 | $0.05$ / $2 \ ms$ | $0.004\%$ | $0\%$ | $1.1 \ s$ | 0 |
| 500 | $10.7\%$ / $17\%$ | $86\%$ | $33.7 \ MB$ | 753 | $0.05$ / $2 \ ms$ | $0.003\%$ | $0\%$ | $0.9 \ s$ | 0 |
| 1000 | $24.6\%$ / $44\%$ | $92\%$ | $71.4 \ MB$ | 1503 | $0.05$ / $2 \ ms$ | $0.007\%$ | $0\%$ | $0.35 \ s$ | 0 |
| 2000 | $103.6\%$ / $182\%$ | $113\%$ | $133.7 \ MB$ | 3003 | $1.78$ / $108 \ ms$ | $2.13\%$ | $0.07\%$ | $0.27 \ s$ | 0 |
| 2500 | $90.7\%$ / $198\%$ | $120\%$ | $140.4 \ MB$ | 3752 | $5.34$ / $232 \ ms$ | $5.65\%$ | $0.07\%$ | $0.17 \ s$ | 0 |
| 3000 | $116.6\%$ / saturated | $131\%$ | $170.0 \ MB$ | 4466 | $28.19$ / $5566 \ ms$ | $47.06\%$ | $5.54\%$ | $1.5 \ s$ | 0 |
| 4000 | $134.2\%$ / saturated | $124\%$ | $202.2 \ MB$ | 5314 | $38.32$ / $6121 \ ms$ | $46.11\%$ | $6.11\%$ | $10.9 \ s$ | 614 |
| 5000 | $127.0\%$ / saturated | $79\%$ | $196.4 \ MB$ | 5494 | $33.84$ / $3135 \ ms$ | $44.10\%$ | $6.74\%$ | $30.6 \ s$ | 2482 |

Up to $N = 1000$, the server is barely loaded: every tick is on time (p99 lateness $0.05 \ ms$), and CPU and memory grow about linearly with $N$, at around $2.5\%$ CPU and $70 \ MB$ per 1000 bots. Between $N = 1000$ and $N = 2000$, CPU grows much faster than $N$ (from $24.6\%$ to $103.6\%$), and occasional late ticks appear. At $N = 2500$, $5.65\%$ of ticks are more than $1 \ ms$ late, but only $0.07\%$ are more than a full tick late. At $N = 3000$, the server slows down significantly: $47\%$ of ticks are more than $1 \ ms$ late, $5.5\%$ are more than a full tick late, and the worst tick is over $5 \ s$ late. From $N = 4000$, the queue times grow to tens of seconds and clients start seeing errors, mostly while all bots connect during the 10-second ramp-up.

At $N \geq 3000$, the server is the bottleneck, not the client: the server's CPU stays at its $200\%$ limit for the busy part of each run, while the client VM's CPU has headroom (a mean of $79\%$ at $N = 5000$). Peaks above $200\%$ in ```pidstat```'s output are an artifact of ```pidstat``` itself being starved of CPU and sampling late, which is itself a sign of saturation. Similarly, ```measure.sh``` sampled memory only about every $10 \ s$ instead of every second at $N \geq 3000$, as reading the memory maps of a process with thousands of threads competes for the saturated CPU.

Thus, the multi-threaded server can take a maximum load of about $N = 2500$, and following the spec, we use double that, $N = 5000$, as the upper bound for the 30-minute runs. These short runs keep almost every bot active (a game lasts about $47 \ s$), so they are a heavier load than the $80\%$ active target of the 30-minute runs.

### 30-minute runs: multi-threaded server
We then ran ```gce/run-test.sh threads <N> 1800 --bots random-bot:<N/4 - 1>,good-bot:1``` for $N = 10, 100, 500, 1000, 2000, 2500$ (```random-bot:1,good-bot:1``` for $N = 10$), on the same testbed. The bots were active $78.4\%$ to $80.9\%$ of the time, close to the $80\%$ target, and no run had client errors. We did not run $N = 5000$: a 30-minute run writes around $48 \ KB$ of traces and tick offsets per game, or around $1.8 \ GB$ at $N = 2500$, and the server VM's $10 \ GB$ disk did not have room for the estimated $2.5$ to $4.5 \ GB$ of $N = 5000$.

| $N$ | Games | Server CPU mean | Server memory | p99 / max tick lateness | Ticks $> 1 \ ms$ late | Ticks $> 16.7 \ ms$ late | p50 / p99 queue time | Fun mean |
|---|---|---|---|---|---|---|---|---|
| 10 | 413 | $0.5\%$ | $3.2 \ MB$ | $0.02$ / $3 \ ms$ | $0.007\%$ | $0\%$ | $0.46$ / $11.6 \ s$ | $0.81$ |
| 100 | 1657 | $3.7\%$ | $11.5 \ MB$ | $0.04$ / $4 \ ms$ | $0.005\%$ | $0\%$ | $0.09$ / $5.3 \ s$ | $0.89$ |
| 500 | 7533 | $28.5\%$ | $40.3 \ MB$ | $0.05$ / $2 \ ms$ | $0.006\%$ | $0\%$ | $0.02$ / $2.2 \ s$ | $0.92$ |
| 1000 | 14824 | $61.8\%$ | $78.2 \ MB$ | $0.07$ / $28 \ ms$ | $0.05\%$ | $0\%$ | $0.01$ / $1.2 \ s$ | $0.93$ |
| 2000 | 29581 | $128.5\%$ | $155.1 \ MB$ | $1.49$ / $383 \ ms$ | $1.47\%$ | $0.16\%$ | $0.01$ / $0.7 \ s$ | $0.93$ |
| 2500 | 36884 | $174.5\%$ | $192.8 \ MB$ | $15.06$ / $4440 \ ms$ | $19.60\%$ | $0.76\%$ | $0.01$ / $1.0 \ s$ | $0.93$ |

Up to $N = 1000$, the multi-threaded server keeps every tick on time (p99 lateness under $0.1 \ ms$, no tick more than a full tick late), and memory grows linearly at around $78 \ KB$ per bot, since each bot adds a connection thread and half of a game thread. CPU grows faster than linearly, from $28.5\%$ at $N = 500$ to $61.8\%$ at $N = 1000$ and $128.5\%$ at $N = 2000$, as the scheduler has to switch between more and more threads that each wake up every $16.67 \ ms$. At $N = 2000$, a small fraction of ticks are late, and at $N = 2500$, the server is at $175\%$ of its $200\%$ CPU and $19.6\%$ of ticks are more than $1 \ ms$ late, with the worst over $4 \ s$ late.

The 30-minute run at $N = 2500$ is noticeably worse than the 120-second run at the same $N$ (p99 lateness of $15.06 \ ms$ versus $5.34 \ ms$), even though fewer bots are active at a time. Over 30 minutes, the server spends much longer at its peak load, so the occasional bursts that push it over its CPU limit happen more often. Thus, for sustained load, the multi-threaded server's maximum load is between $N = 2000$ and $N = 2500$.

Queue times are longest at small $N$: at $N = 10$, only around 2 bots are idle at any time, so a bot often waits for the Elo window to widen until another bot finishes its game. As $N$ grows, there are more bots of similar Elo in the queue, so the median queue time falls to around $10 \ ms$, about one matchmaker round, and fun increases from $0.81$ to $0.93$.

Peaks of server CPU above $200\%$ in ```pidstat```'s output (up to $658\%$ at $N = 2500$) are artifacts of late samples, as in the upper-bound sweep, so we only report the mean.

## 5. Analysis

## 6. Optimizations

## 7. Multiplayer Bot

## 8. Conclusion