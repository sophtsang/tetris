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
and all three servers drive the same ```GameSession::tick()``` and share the same ```Leaderboard``` and ### [```load_generator```](src/bin/load-generator.rs)
The ```load_generator``` module contains logic for whatever ```load-generator``` needs: a load generator for part 5. It runs ```N``` bots concurrently against a server for a fixed duration, where each bot registers, queues, plays, waits a random delay, and queues again.

The workload is modeled as follows:
- Every bot is its own OS thread running the real bot through the real blocking ```Client```, and keeps one TCP connection for all its games.
- Bots start at uniformly random times within ```--ramp-secs```, so the server does not get ```N``` connections in the same instant.
- After each game, a bot is idle for an exponentially distributed time, which is memoryless, so arrivals back into the queue look like a Poisson process. Its mean is $active\_time \times \frac{1 - a}{a}$, where $active\_time$ is how long the bot just spent queuing and playing and $a$ is ```--active-target```. On average, each bot is then active a fraction $a$ of the time, regardless of how long the games turn out to be.
- At the end of ```--duration-secs```, bots stop queuing, and the generator exits once every game in progress has finished, so no game is cut off and counted as a disconnect.

The output is one CSV line every ```--report-secs``` on stdout: ```elapsed_s,idle,queued,playing,active_pct,bot_games,wins,losses,draws,errors```. A game between two of this generator's bots counts once for each bot.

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

The RTT from the client VM to the server VM, measured with ```ping -c 10 10.0.0.2```, is TODO ms (required to be below $1.0 \ ms$). The largest ```N``` tested is TODO.

The testbed is created and driven from a laptop by the scripts in [```gce/```](gce/README.md):
- ```create.sh``` reuses the server VM and creates ```NUM_CLIENTS``` client VMs on its subnet, with firewall rules allowing all internal traffic.
- ```tune.sh``` runs on every boot of every VM. It raises the Linux limits that thousands of threads and connections hit long before the CPU does: open files (one per connection), ```kernel.pid_max```, ```kernel.threads-max``` and ```vm.max_map_count``` (each thread uses a pid and a stack mapping), systemd's ```TasksMax``` for ssh sessions, the ephemeral port range (each client VM opens thousands of connections to one server ```ip:port```), and the listen backlog. It also installs ```pidstat```.
- ```deploy.sh``` builds the binaries on the first client VM and copies them to the server VM and every other client VM. The build runs on the client because it has the older glibc (Debian 12, against the server's Debian 13), and a binary built against an older glibc runs on a newer one but not the other way around. At run time, each VM still uses its own glibc and allocator. We do not build a static musl binary locally, since musl's allocator is much slower under many threads and would skew the CPU and memory measurements.
- ```run-test.sh <mode> <N> <duration_secs>``` starts ```tetris-server --mode <mode>``` with ```--trace-dir```, ```--tick-stats``` and ```--match-stats```, starts ```measure.sh``` next to it, splits ```N``` bots evenly across the client VMs' ```load-generator```s, waits for every generator to finish, and copies all outputs to ```results/<mode>-n<N>/```.
- ```analyze.py``` summarizes every run into ```results/summary.csv``` and plots each metric against ```N```, one line per mode, in ```results/plots/```.

The same commands measure all three concurrency paradigms, as only ```--mode``` changes between them. For a paradigm's measurements to be complete, its server must:
1. Honor ```--tick-stats``` (via ```TickRecorder``` and ```write_game_files```), ```--trace-dir```, ```--leaderboard-file```, and ```--match-stats```, appending ```time_s,queue_us_p0,queue_us_p1,fun``` rows about once a second. The flags are shared through ```ServerArgs```, but each server writes its own outputs.
2. For multi-process, run every child process under the name ```tetris-server``` (for example by re-running ```std::env::current_exe()``` with ```--game-session```), since ```measure.sh``` and ```pidstat``` find the server's processes by that exact name.

### Running the measurements
With ```PROJECT```, ```ZONE```, ```SERVER_VM``` and ```NUM_CLIENTS``` exported, each paradigm is measured by:
1. ```gce/deploy.sh```, after any code change.
2. Short runs to find the upper bound of ```N```: ```gce/run-test.sh <mode> <N> 120 --bots good-bot``` for $N = 10, 100, 500, 1000, 2000, 5000, \ldots$, until tick lateness, CPU, memory or client errors show the paradigm slowing down significantly. The upper bound is then double that ```N```.
3. Real runs of ```1800``` seconds for every ```N``` up to the upper bound.
4. ```python3 gce/analyze.py results```.

If the client VM saturates first (client errors and an active fraction well below $80\%$ while the server still has CPU to spare), more client VMs are added by rerunning ```create.sh``` and ```deploy.sh``` with a larger ```NUM_CLIENTS```.

## 3. Methodology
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

## 5. Analysis

## 6. Optimizations

## 7. Multiplayer Bot

## 8. Conclusion