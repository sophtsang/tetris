# P6 Document
**Members**: Cam Mazzacane (clm357), Utku Melemetci (um44), Sidharth Rao (smr353), Xueqing Tsang (xt73)

## 1. Design:

### [```tetris```](src/tetris/mod.rs)
The ```tetris``` module contains the Tetris code that was implemented in P5.

### [```client```](src/client.rs)
The ```client``` module contains logic for whatever ```tetris-client``` needs: a thin wrapper around the tetris bot which registers with a server, requests to play a game with another bot, and then plays the game for real over the network.

It replaces the P5 in-process harness with one that exchanges the bot's moves with the server over TCP. After ```GAME_START```, the bot is built from ```config.with_seed(seed)``` (```bot_from_config```), so its own copy of both games spawns the same pieces as the server's. Every ```FRAME``` is passed to ```update_with``` with the bot's own action first, swapping the two actions if the bot is player 1, as the P5 bots expect.

The client sets ```TCP_NODELAY``` on its socket. Without it, Nagle's algorithm holds each ```INPUT``` until the server acknowledges the previous one, and that acknowledgement only arrives with the next ```FRAME```. Thus, every move reached the server just after the tick it was chosen for and was applied one tick late, even though the bot answered each ```FRAME``` within $3$ to $6 \ ms$. A bot that always acts on a state that is one tick old keeps overshooting, which showed up in the traces as long ```LRLRLR...``` runs, and the ```good-bot``` lost every game to ```random-bot``` (see Multiplayer Bot).

### [```server```](src/server/mod.rs)
The ```server``` module contains logic for whatever ```tetris-server``` needs: a server which keeps track of registered bots (and their win/loss/tie/elo), matchmakes waiting bots against each other, runs every game session, and keeps a leaderboard.

The three concurrency paradigms are:
1) [```multi_process```](src/server/multi_process.rs)
2) [```threads```](src/server/threads/mod.rs)
3) [```async_server```](src/server/async_server.rs)

and all three servers drive the same ```GameSession::tick()``` and share the same ```Leaderboard``` and ```Matchmaker```. Code that does not depend on the paradigm lives in [```common```](src/server/common.rs): the tick period ```TICK_PERIOD``` $= \frac{1}{60} \ s$ (kept in nanoseconds), unique game ids of the form ```<server start time>-<counter>```, and ```write_game_files```, which writes a finished game's trace and tick stats.

#### Multi-threaded server
The multi-threaded server ([```threads```](src/server/threads/mod.rs)) uses one thread per connection and one thread per game, plus one matchmaker thread and one saver thread:
1) **Connection threads** ([```connection.rs```](src/server/threads/connection.rs)): the main thread accepts connections and spawns one thread per client, which blocks on reading lines and answers ```REGISTER```, ```LEADERBOARD``` and ```MATCHMAKE``` itself. An ```INPUT``` is stored straight into the game's ```GameSession``` with ```submit_input```.
2) **Game threads** ([```game.rs```](src/server/threads/game.rs)): the matchmaker spawns one thread per game, which sends ```GAME_START``` to both players and runs the tick loop. Tick ```k``` is scheduled at the absolute deadline ```start + k * TICK_PERIOD```, rather than ```TICK_PERIOD``` after the previous tick, so a late tick does not push back every later tick. On each tick, the thread records the tick's timestamp, calls ```GameSession::tick()``` (which applies whatever input each player has submitted, or ```E```), and writes the ```FRAME``` to both players. The game thread never waits for a client.
3) **Matchmaker thread**: every $10 \ ms$, it takes the pairs ```Matchmaker::take_pairs``` chooses and spawns a game thread for each pair, after releasing the lobby lock.
4) **Saver thread**: every second, it appends new rows to the match stats CSV and, if the leaderboard changed, saves it to disk. The leaderboard is serialized under its lock but written after releasing it, so slow disk writes never block a game from recording its result.

Thus, a server with ```N``` connected bots runs about $N + \frac{N}{2} + 3$ threads ($1503$ at $N = 1000$). We chose one thread per game over a thread pool because each game has to wake up every $16.67 \ ms$ at its own deadline: a blocking ```sleep``` per game is simple and keeps every game's timing independent, at the cost of a stack and a context switch per game per tick, which our results show is the bottleneck past $N = 2000$.

The shared state is one ```Server``` struct behind an ```Arc```, with the following synchronization:

| state | protected by | used by |
|---|---|---|
| ```Leaderboard``` | ```Mutex``` | connection threads (register, leaderboard, Elo when queuing), game threads (result), saver thread |
| ```Lobby```: the ```Matchmaker``` queue and a map from username to its connection | ```Mutex``` | connection threads (matchmake, disconnect), matchmaker thread, game threads (freeing both players) |
| a connection's socket writer | ```Mutex``` per connection | its connection thread (replies) and its game thread (```GAME_START```, ```FRAME```, ```GAMEOVER```), so lines never interleave |
| a connection's current game | ```Mutex<Option<GameLink>>``` per connection | the connection thread routes ```INPUT``` to the game's ```GameSession```, which is behind its own ```Mutex``` |
| leaderboard changed, connection closed | ```AtomicBool``` | a flag that does not need to be read together with any other state |
| next game id | ```AtomicU64``` | ```fetch_add``` gives every game thread a unique id without a lock |

No thread ever holds two of these locks at once, except a connection's game lock followed by that game's ```GameSession``` lock, always in that order, so the server cannot deadlock. For example, a bot's Elo is read from the leaderboard and released before the lobby lock is taken to queue it. We did not use semaphores or barriers, since no thread waits for a fixed number of others: game threads only wait for their own deadline.

The leaderboard stays consistent because ```record_result``` updates both bots' records in one call under the leaderboard lock, so a ```LEADERBOARD``` request sees either both ratings before a game or both after. It is saved by writing a temporary file and renaming it over the old one, so a crash during a save never leaves a half-written leaderboard.

We did not parallelize matchmaking. ```take_pairs``` is $O(n \log n)$ in the queue length and runs once every $10 \ ms$ on a queue that typically holds a few dozen bots, which is negligible next to the game threads, and a single matchmaker sees the whole queue at once, so it can pick the best pairs globally.

Each socket sets ```TCP_NODELAY```, as every ```FRAME``` is a small message that should be sent immediately, and a write timeout of $2 \ s$, so a client that stops reading counts as disconnected instead of blocking its game thread forever. A client that disconnects during a game loses it; one that disconnects while queued is removed from the queue.

#### Multi-process server


#### Async server
The async server ([```async_server```](src/server/async_server/mod.rs)) has the same structure as the multi-threaded server, but every thread is a ```tokio``` task on the default multi-threaded runtime, which runs all tasks on one worker thread per CPU:
1) One task per connection ([```connection.rs```](src/server/async_server/connection.rs)) reads lines with ```AsyncBufReadExt::read_line``` on the read half of the socket.
2) One task per game ([```game.rs```](src/server/async_server/game.rs)) sleeps with ```tokio::time::sleep``` until each tick's absolute deadline, then ticks the game and writes the ```FRAME``` to both players.
3) One matchmaker task runs every $10 \ ms$, and one saver task runs every second.

The shared state and its ```std::sync::Mutex```es are the same as in the multi-threaded server, and every one of them is held only for a few operations and never across an ```.await```, so a task never blocks a worker thread while it waits. For example, a connection task clones its ```GameLink``` out of its game lock before it ```.await```s anything. The only lock that is held across an ```.await``` is each connection's writer, which is a ```tokio::sync::Mutex``` around the socket's write half: a game task and a connection task can both write to the same client, and while one waits for the socket, the other yields instead of blocking a worker thread. Every write is wrapped in a $2 \ s$ ```tokio::time::timeout```, the async version of the multi-threaded server's write timeout. File writes block, so the traces, tick stats and leaderboard are written with ```spawn_blocking``` on tokio's blocking thread pool, and the match stats with ```tokio::fs```.

Tokio's timers have a resolution of $1 \ ms$, so ```sleep``` can wake a task up to $1 \ ms$ after the tick's deadline. On a laptop with only 40 bots, $11.3\%$ of the async server's ticks were more than $1 \ ms$ late, compared to $0.7\%$ for the multi-process server, so the async server's tick lateness has a floor of about $1 \ ms$ that does not come from load.

#### Choices shared by all three servers
**Connections.** Every server plays a game on the same TCP connection that the client used to ```MATCHMAKE```, rather than opening a new one. This keeps one socket (and one file descriptor) per bot instead of two, needs no way to tell a new connection which game it belongs to, and lets a bot queue again right after ```GAMEOVER```. In the multi-process server, it means handing that socket to the game process and back, rather than the game process accepting its own connections.

**Malformed lines inside a game.** A malformed line inside a game is ignored and the player's input slot is left unchanged, rather than answered with ```ERR```. The client is not reading replies during a game, only ```FRAME```s, so an ```ERR``` in between ```FRAME```s could confuse it, and ignoring the line is the same as the client having sent nothing, which already means ```E```. We would not want this if inputs could be lost or corrupted in a way the client needs to know about (e.g. a buggy client that never learns its moves are malformed), or for a human player, for whom a silently dropped move is confusing; there, the server should report the error out of band.

**Which paradigm was easiest.** The multi-threaded server was the easiest to design and implement: blocking reads, one ```sleep``` per game and a few ```Mutex```es map directly onto the problem. The async server reused the same design almost line for line, with the extra care of never holding a ```std::sync::Mutex``` across an ```.await```. The multi-process server was the hardest, since without threads the parent had to become an event loop with non-blocking sockets, output buffers and ```poll```, and passing sockets to child processes needed ```fork```/```exec``` details (```dup2``` in ```pre_exec```) that the other two servers never deal with.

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
The ```matchmaking``` module contains the matchmaking queue. Each queued bot is stored as a ```QueuedBot``` with its username, its Elo when it queued, and the time it queued.

We define the fun of a match as $fun = 1 - 2 \times |E - 0.5|$, where $E$ is the Elo expected score of one player against the other (```fun_score```). A match between two bots of equal Elo, where both have a $50\%$ chance of winning, has $fun = 1$, and a match that one bot is certain to win has $fun = 0$. This follows the idea that a game is most fun when either player could win, and it is symmetric in the two players.

A FIFO queue minimizes queue times but ignores fun, while only matching bots of nearly equal Elo maximizes fun but can leave bots with unusual Elos waiting forever. Our ```take_pairs``` balances the two by giving every bot an Elo window that widens the longer it waits:
$$allowed\_gap = 50 + 25 \times seconds\_waited$$
On every call:
1) The queue is sorted by Elo, and a doubly linked list over this order keeps track of which bots are still unmatched.
2) Bots are visited from the one that has waited longest to the one that has waited least. Each unmatched bot looks at its closest unmatched neighbour in Elo (on either side), and the two are paired if their Elo gap is at most the larger of their two windows. Both are then removed from the linked list.
3) Bots that were not paired stay in the queue, and their windows keep widening.

So a bot is first matched with bots of about the same Elo, and after waiting $s$ seconds it accepts any bot within $50 + 25s$ Elo, e.g. any bot within $300$ Elo after $10 \ s$. Visiting the longest waiting bots first means they get the first pick, and using the larger of the two windows means a bot that has waited a long time can also be matched with a bot that just queued. Sorting is $O(n \log n)$ and each bot is then visited once with $O(1)$ work for its neighbours.

The algorithm is plain data with no locking, so all three servers can share it and wrap it in their own synchronization.

### [```leaderboard```](src/leaderboard.rs)
The ```leaderboard``` module contains registered bots and their records. Saved to disk so it survives restarts.

Every bot starts with an Elo of $1000$. After a game, both bots' Elos are updated with $K = 32$: $elo' = elo + K \times (score - E)$, where $score$ is $1$, $0.5$ or $0$ for a win, draw or loss, and $E = \frac{1}{1 + 10^{(elo_{opponent} - elo) / 400}}$. Both expected scores are computed from the old Elos before either is updated.

Both players' ratings change in one call (```record_result```), so a ```LEADERBOARD``` request never sees one bot updated and the other not. Each server mode chooses how to protect this (mutex, single owner process, tokio lock or actor task). Leaderboard rows are sorted by Elo, with ties broken by username.

The leaderboard is saved as JSON to ```--leaderboard-file``` and loaded when the server starts (a missing file means an empty leaderboard). JSON is easy to read and debug, and it is only written about once a second, so its size and speed do not matter. ```serde_json```'s ```float_roundtrip``` feature is enabled so that Elos are read back exactly as they were written.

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
Our first runs on the testbed used only ```good-bot```s. With just $N = 10$ ```good-bot```s, the client VM's ```load-generator``` used a mean of $161\%$ CPU out of $200\%$ (2 vCPUs), while the server used $0.3\%$. These runs were made before we fixed the client's missing ```TCP_NODELAY``` (see ```client```), which made every ```good-bot``` replan on almost every tick. After the fix, we measured the same workload again on a laptop, running the server and $N = 10$ ```good-bot```s for $60 \ s$, once with ```load-generator``` on all 22 CPUs and once pinned to 2 CPUs with ```taskset```, the same as a client VM:

| ```load-generator``` CPUs | CPU used | Games | Median game length | Fraction of applied actions that are ```E``` |
|---|---|---|---|---|
| all 22 | $226\%$ | 9 | 1437 ticks | $0.03\%$ |
| 2 (same as a client VM) | $131\%$ of $200\%$ | 28 | 250 ticks | $37.2\%$ |

Every ```good-bot``` plans each piece with a parallel search, and 10 of them sharing 2 CPUs often miss the $16.67 \ ms$ tick: their ```INPUT``` arrives after the server has ticked, so ```E``` is applied instead, as the protocol intends. When the applied action does not match its plan, the bot discards the plan and searches again, which costs even more CPU, so the bot falls further behind and tops out much sooner.

Thus, a client VM saturates at around a dozen ```good-bot```s, long before the server does, and ```good-bot```s alone cannot load the server enough to find its upper bound. However, the server's work per tick is the same regardless of which inputs the bots send: it ticks both games at 60 Hz, applies two actions and sends two ```FRAME```s. So we load the server mostly with the cheap ```random-bot```, and mix in about 4 ```good-bot```s per client VM so that Elo and fun are not completely flat. A ```random-bot``` game lasts about $47 \ s$, which keeps the rate of new matches realistic. We also simulated cheaper alternatives: a bot that only sends ```E``` lasts a median of $2545$ ticks, similar to ```random-bot```, while random moves including hard drops end a game in a median of $82$ ticks, which would turn the workload into mostly matchmaking churn.

With the mix ```random-bot:49,good-bot:1``` at $N = 200$ for $60 \ s$, the client VM's mean CPU dropped to $62\%$ (mostly the 4 ```good-bot```s), with no client errors, while the server used $3.5\%$ CPU and $12.7 \ MB$ of memory (summed PSS) with a p99 tick lateness of $0.05 \ ms$.

In short upper-bound runs (120 s), almost every bot is still active, since a game lasts about $47 \ s$ and few bots have finished a game and gone idle yet. This is a heavier load than the $80\%$ target, which is acceptable for finding the upper bound. The 30-minute runs settle at the $80\%$ target.

### Quality of service
For measurements of quality of service, we have our ```tick_interval``` value close to $T = \frac{1}{60} \ s = 16.67 \ ms$, but expected times are computed in nanoseconds. Rounding $T$ down to $16666 \ \mu s$ would add around $0.67 \ \mu s$ of fake lateness per tick, which accumulates to around $0.67 * k \ \mu s$ by tick ```k```, or around $12 \ ms$ by tick 18000 for a 5-minute game.

Each tick timestamp $t_k$ is taken with ```std::time::Instant```, which is monotonic and will not jump if the VM's clock gets adjusted. $t_k$ is recorded immediately after the tick loop's sleep wakes up, before draining the input slots or doing any other work for that tick. The tick loop sleeps until the absolute deadline $start + k \times T$ instead of sleeping $T$ after the previous tick, so one late tick does not push back every tick after it.

Tick timestamps are kept in memory via one ```Vec<u32>``` per game, which stores the offset of each tick from $t_0$ in microseconds. The ```Vec``` is preallocated with capacity ```max_game_ticks``` to prevent reallocation of memory mid-game. The choice of using a ```Vec``` over a histogram was due to the easy translation from ```Vec``` elements to per-tick lines format required by ```--tick-stats```. A ```u32``` holds about 71 minutes of offsets and is exceedingly capable of storing the offsets of a 5-minute game. Such offsets are pushed per tick into the ```Vec``` only if the ```--tick-stats``` flag is passed. Intervals and lateness are computed and written to disk only after the game ends.

At 4 bytes per tick, a full 18000-tick game uses around $72 \ KB$ for its tick offsets, which counts towards the server's own memory usage. All of our runs used ```--tick-stats```, so their memory includes this overhead. Only the pages of the ```Vec``` that have been written count towards PSS, which is about $11 \ KB$ for a $2848$-tick ```random-bot``` game, but pages reused from earlier allocations may already count in full. Thus, at $N = 2500$, with around 1250 games at a time, the tick offsets account for between $14$ and $90 \ MB$ of the server's $193 \ MB$, and memory measurements without ```--tick-stats``` would be lower by that much.

### Memory
The server's memory is sampled every second by [```measure.sh```](gce/measure.sh), which runs on the server VM next to ```tetris-server```. For every process named ```tetris-server```, it reads ```Rss``` and ```Pss``` from ```/proc/<pid>/smaps_rollup``` and the thread count from ```/proc/<pid>/status```, and appends their sums over all processes to ```memory.csv```. We report the peak summed PSS of each run.

RSS counts every page a process has in memory, including pages it shares with other processes, such as the pages of the ```tetris-server``` binary and shared libraries. Summing RSS over processes therefore counts a shared page once per process. PSS (proportional set size) splits each shared page evenly between the processes that share it, so summing PSS over all processes counts every page exactly once. For the multi-threaded and async servers, which are one process, PSS and RSS differ only by the shared library pages (e.g. $78.2$ and $79.9 \ MB$ at $N = 1000$). For the multi-process server, summed PSS is the fair total, as the main process and every game process share the same binary and libraries. Because ```measure.sh``` finds processes by name, every game process must also be named ```tetris-server``` (see Setup).

Reading ```smaps_rollup``` walks every memory mapping of the process, which includes one stack per thread. Under heavy load ($N \geq 3000$), this competes with the saturated server for CPU, and samples were taken only about every $10 \ s$ instead of every second. The peaks we report may therefore miss short spikes.

### CPU utilization
CPU is recorded by ```pidstat -h -u -r -C tetris-server 1```, which prints the CPU usage of every ```tetris-server``` process once a second. ```analyze.py``` sums the processes for each second, so the multi-process server's total includes every game process, and reports the mean and peak over the run, out of $200\%$ for the 2 vCPUs. The client VM's ```load-generator``` is recorded the same way, to check that the clients are not the bottleneck. When the server is saturated, ```pidstat``` itself is starved of CPU and some of its samples cover more than one second, which shows up as peaks above $200\%$. We therefore only use the mean for saturated runs.

### Queue times and fun
When ```take_pairs``` pairs two bots, the server records how long each of them waited in the queue and the match's fun score in ```MatchStats```. These stay in memory, and the server's saver thread appends the new rows to ```--match-stats <file>``` once a second, as ```<time_s>,<queue_us_p0>,<queue_us_p1>,<fun>```. ```analyze.py``` reports the median and p99 queue time over both players of every match, and the mean fun. A bot's queue time is measured from when it is added to the queue (after ```QUEUING``` is sent) to when it is paired, so it does not include the network round trip.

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

All of the runs above were made before we fixed the client's missing ```TCP_NODELAY``` (see ```client```), so the 4 ```good-bot```s in each run lost most of their games and ended at the bottom of the leaderboard (Elo $540$ to $911$). This does not change the server's measurements, since the server does the same work on every tick whatever the inputs are, and the ```good-bot```s make up at most $0.2\%$ of the bots for $N \geq 2000$. The mean fun is mostly from ```random-bot``` against ```random-bot``` matches, whose Elos spread out only through chance (see Multiplayer Bot).

## 5. Analysis

## 6. Optimizations
Based on our measurements, we made the following changes:
1) **Client ```TCP_NODELAY```.** The traces showed the ```good-bot``` oscillating (```LRLRLR...```) and losing to ```random-bot```, and logging the client's sends against the server's ```FRAME```s showed every move landing one tick late because of Nagle's algorithm (see ```client```). Setting ```TCP_NODELAY``` on the client fixed this, and the ```good-bot``` went from losing 17 of 17 games against ```random-bot``` to winning 12 of 14. All three servers also set ```TCP_NODELAY``` on their side, so a ```FRAME``` is never held back waiting for an acknowledgement.
2) **Cheap load bots.** Our first measurements were limited by the client VM, not the server: 10 ```good-bot```s saturated a 2-vCPU client VM. Switching most of the load to ```random-bot```, which does no search, let one client VM drive up to $N = 5000$ bots (see Methodology).
3) **No per-tick I/O for measurements.** Tick timestamps stay in a preallocated ```Vec<u32>``` per game and are written once the game ends, and the match stats are appended once a second, so measuring does not add a write per tick to every game.
4) **Absolute tick deadlines.** Every server sleeps until ```start + k * TICK_PERIOD``` instead of for ```TICK_PERIOD``` after the previous tick, so one late tick does not push back every later tick, and lateness does not accumulate over a game.
5) **Moving results off the server VM.** A 30-minute run writes around $48 \ KB$ of traces and tick stats per game, and our first runs filled the server VM's $10 \ GB$ disk during $N = 2000$. ```run-test.sh``` now streams each run's results to the laptop and deletes them from the server VM.

We considered but did not have time to measure these memory and CPU optimizations:
1) **Smaller thread stacks** (multi-threaded server). Every thread reserves a $2 \ MB$ stack by default, of which only the pages it touches count towards PSS. ```std::thread::Builder::stack_size``` could lower the reservation, but the measured cost is already only around $78 \ KB$ per bot, most of which is not stack.
2) **Fewer threads per game** (multi-threaded server). A game's two connection threads and its game thread could become one thread, or games could share a pool of threads that each tick many games, so the number of threads that wake up every $16.67 \ ms$ no longer grows with $N$. Our results suggest that the cost of switching between around 3750 threads is what saturates the CPU at $N = 2500$.
3) **Not running ```--tick-stats``` during memory runs**, which would remove up to $72 \ KB$ of tick offsets per game from the memory measurements.
4) **One process for many games** (multi-process server). Each game process pays for its own copy of the resources, its own heap and its own page tables. A pool of game processes that each run many games would keep the isolation between groups of games while sharing those costs.

## 7. Multiplayer Bot
### Best bot submission
Our best bot submission is ```good-bot``` (```MultiplayerPlacementBot```), packaged as its own crate in [```best-bot/```](best-bot/Cargo.toml) so that its only binary is the bot itself. ```best-bot``` has the same command line as ```tetris-client```, but always plays ```good-bot```:
```
best-bot --server <host:port> register --username <name>
best-bot --server <host:port> matchmake --username <name> [--resources <dir>]
best-bot --server <host:port> leaderboard
```
Since ```cargo package``` only includes files inside a crate's directory, the crate has its own copy of the Tetris engine and bots (```src/tetris/```), ```protocol.rs```, ```client.rs``` (including the ```TCP_NODELAY``` fix) and ```resources/```, rather than depending on the main crate. If ```--resources``` is not given, it uses ```./resources``` if it exists, and otherwise the crate's own ```resources/```. It is built with ```cd best-bot && cargo build --release```, and ```cargo package``` in ```best-bot/``` produces a crate that builds only the ```best-bot``` binary.

### Changes since P5
The ```good-bot```'s search is unchanged from P5 (see the P5 design document): it searches every placement of the current piece and the next piece (```DEPTH = 1```) in parallel with Rayon, plans once per piece, and replans whenever the applied action does not match its plan. We made the following changes for P6:
1) ```MultiplayerPlacementBot::from_config``` builds the bot from an already loaded config, which the client reseeds with the seed from ```GAME_START```, so the bot's copy of both games spawns the same pieces as the server's.
2) ```random-bot``` (```RandomBot```) plays a uniformly random move out of ```C```, ```W```, ```L```, ```R```, ```D``` and ```E``` every tick using a xorshift generator. It never hard drops and does no search, so it uses almost no CPU, and its games last about $2848$ ticks ($47 \ s$) before a player tops out. It is the bulk of the Part 5 workload (see Methodology).
3) ```bot_from_config``` and ```BOT_NAMES``` look up the three bots (```good-bot```, ```bad-bot```, ```random-bot```) by name for ```tetris-client``` and ```load-generator```.

The biggest improvement to how the ```good-bot``` plays over the network came from the client, not the bot: setting ```TCP_NODELAY``` (see ```client```). Before this fix, every move was applied one tick late and the ```good-bot``` lost every game to ```random-bot```.

### Do stronger bots always beat weaker bots?
We played every pair of bots against each other on a laptop for $240 \ s$, with one server and ```load-generator --n 2```, so the same two bots play each other again and again, before and after the client fix:

| match | games | result | median game length |
|---|---|---|---|
| ```good-bot``` vs ```bad-bot``` | 29 | 29 wins, 0 losses | 12 ticks |
| ```random-bot``` vs ```bad-bot``` | 29 | 29 wins, 0 losses | 12 ticks |
| ```good-bot``` vs ```random-bot``` | 14 | 12 wins, 2 losses | 858 ticks |
| ```good-bot``` vs ```good-bot``` | 9 | 8 draws, 1 win | 1553 ticks |
| ```good-bot``` vs ```random-bot```, before the fix | 17 | 0 wins, 17 losses | 752 ticks |
| ```good-bot``` vs ```good-bot```, before the fix | 22 | 22 draws | 825 ticks |

```bad-bot``` hard drops every piece and tops out after about 12 ticks, before any other bot can, so it always loses. ```good-bot``` usually beats ```random-bot```, but not always: in 2 of 14 games, the ```good-bot``` topped out first. ```random-bot``` never clears a line and never sends garbage, so these losses come from the ```good-bot```'s own board, as its ```DEPTH = 1``` search only judges the board after the next piece and can still build up holes.

Two ```good-bot```s almost always draw. Both players get the same seed and so the same pieces, and the ```good-bot``` is deterministic, so two ```good-bot```s make exactly the same moves and top out on the same tick. Only a move that misses its tick (and becomes ```E```) on one side breaks the symmetry, which decided the 1 game that was not a draw. Thus, between bots of similar strength, the result is decided by timing rather than skill, and a "slightly weaker" bot would beat a stronger one whenever the stronger one falls behind.

### Is Elo a good fit?
Elo assumes that the chance of one player beating another depends only on the difference in their ratings. This does not fit our bots well:
1) **Results between different bots are nearly certain.** ```good-bot``` beat ```bad-bot``` 29 times out of 29, so the gap between them keeps growing by up to $K = 32$ per game (to $1198$ against $802$ after 29 games) and would grow forever, as Elo has no notion of a result being certain.
2) **Identical bots spread out by chance.** In our 30-minute runs, every ```random-bot``` plays the same way, but after about 29 games each, their Elos spread out with a standard deviation of around $80$ (from $731$ to $1258$ at $N = 2000$), purely from wins and losses by chance. Our matchmaking then treats this noise as differences in skill.
3) **Draws are common.** Two equal ```good-bot```s draw almost every game, which Elo handles ($score = 0.5$), but it makes ratings between similar strong bots move very little.

A system that also tracks how certain each rating is, such as Glicko or TrueSkill, would fit better: a new bot's rating would move quickly and then settle as it plays more games, rather than every game moving the rating by up to $K = 32$, so chance results between identical bots would spread their ratings much less.

## 8. Conclusion
**A million concurrent clients.** For a Tetris server under our protocol with a million or more clients, we think async is the most appropriate paradigm. Every game is the same small amount of work every $16.67 \ ms$, and every client is a socket that is idle almost all the time, which is exactly the workload async runtimes are built for: a task costs a few hundred bytes to a few kilobytes and switching between tasks does not go through the kernel. A thread per connection and per game would need around 1.5 million threads, each with its own stack and its own kernel scheduling, and our multi-threaded server already spends most of its CPU switching between threads at $N = 2500$. At around $78 \ KB$ per bot, a million bots would need around $78 \ GB$ of memory for the threads alone. A process per game adds a process (and its page tables and a copy of the resources) for every 2 clients on top of that, so 500,000 processes for a million clients. No single machine runs a million clients at 60 Hz, so in practice the server would be many async server instances behind a matchmaking service, each handling as many games as its CPUs allow.

**UDP netcode.** With a more realistic netcode built on UDP, the server would no longer keep a TCP connection per client: it would read datagrams from one socket and send each game's state at a fixed rate, accepting that some packets are lost. That makes async (or a few threads each running a fixed set of games in an event loop) even more attractive, as there are no per-connection sockets to block on at all, and a whole machine could be served from a handful of UDP sockets. The multi-process design would fit worse, as handing one UDP socket to many game processes would need the parent to forward every datagram.

**Running bots on the server.** If the server had to run its own bots, the work per tick would be dominated by bot searches, which are CPU-heavy and take far longer than a tick of the game itself (our ```good-bot```'s search uses several milliseconds of CPU per piece, in parallel with Rayon). Running them on async worker threads would block the runtime and make every game on that worker late, so bots would have to run on a separate thread pool (e.g. ```spawn_blocking``` or Rayon), with the async part only handling the network. Processes would also become more attractive: a bot in its own process is isolated, can be limited with CPU quotas, and a crashing or misbehaving bot cannot take down the server or other games. So we would choose async for the network and matchmaking, with bots on a separate pool of threads or processes sized to the machine's CPUs.

**More regions.** Supporting more regions needs one or more server instances per region, so that each player's moves reach their game server within a tick. This raises several complications:
1) **Consistent leaderboard.** Every region updates Elos, so the leaderboard can no longer be one file behind one lock. It needs a shared database or a primary that all regions send results to, and a ```LEADERBOARD``` in one region may not yet show a game that just finished in another.
2) **Unique usernames and one game at a time.** Registering the same username in two regions at once, or a bot queuing in two regions at once, needs coordination between regions (e.g. a global registry of usernames and of who is playing).
3) **Matchmaking across regions.** Matching only within a region keeps latency low but splits the queue, which increases queue times and lowers fun in regions with few players. Matching across regions means one of the two players has a high latency, which is unfair under a protocol where a move that arrives late becomes ```E```.
4) **Game ids and traces** have to be unique across all servers, e.g. by prefixing them with the region and server.
5) **Failures.** A region or the link between regions can fail, so results that could not be sent to the shared leaderboard have to be retried without being counted twice.