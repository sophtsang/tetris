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

### [```load_generator```](src/bin/load_generator.rs)
The ```load_generator``` module contains logic for whatever ```load-generator``` needs: a load generator for part 5. 

This runs on the client VM and launches multiple instances of ```tetris-client```with unique usernames and (possibly) different bot implementations. Recommended that this is implemented using ```tokio```. 

Workload must satisfy the following conditions:
1) After fixing your workload distribution, ```load-generator``` should accept an integer input ```N``` that determines how many bots are in your server.
2) Workload's duration should span at least 30 minutes, where bots will queue up to find matches.
3) Best to have several "weaker" or "different" versions of your bot.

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

In particular, the game's quality of service is approximaged by the tick rate, and ```TickRecorder``` implements the logic for measuring tick rate and provides support for the ```---tick-stats <dir>``` flag, which logs tick interval and lateness for every tick ```k```.

## 2. Setup:

## 3. Methodology

## 4. Results

## 5. Analysis

## 6. Optimizations

## 7. Multiplayer Bot

## 8. Conclusion