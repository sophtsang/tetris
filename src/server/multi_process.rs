//! Part 3: `--mode multi-process`. The main process handles registration,
//! the leaderboard and matchmaking. Each game runs in a child process
//! (`std::process::Command` running this binary with `--game-session`), which
//! reports the result back over a pipe, stdout or socket (explain the choice
//! in the report). No threads anywhere, including in the child.

use std::{
    collections::HashMap,
    io::{self, BufRead, BufReader, Write},
    net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream},
    os::fd::{AsRawFd, FromRawFd, IntoRawFd},
    process::{ChildStdin, ChildStdout, Stdio},
    thread,
    time::{Duration, Instant},
};

use crate::{
    leaderboard::Leaderboard,
    load_resources::load_resources,
    matchmaking::{Matchmaker, QueuedBot},
    protocol::{Request, Response},
    server::common::{TICK_PERIOD, outcome_for, write_game_files},
    session::{GameResult, GameSession},
    stats::TickRecorder,
};

use super::ServerArgs;

/// The main (parent) server process.
pub fn run(args: &ServerArgs) -> io::Result<()> {
    // let (config, tetrominoes) =
    //     load_resources(&args.resources).map_err(|e| io::Error::other(e.to_string()))?;

    let mut leaderboard = Leaderboard::load(&args.leaderboard_file)?;
    let mut matchmaker = Matchmaker::new();

    for dir in [&args.trace_dir, &args.tick_stats].into_iter().flatten() {
        std::fs::create_dir_all(dir)?;
    }

    let listen_addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(0, 0, 0, 0), args.port));
    let listener = TcpListener::bind(listen_addr)?;
    listener.set_nonblocking(true)?;
    eprintln!("tetris-server (threads) listening on port {}", args.port);

    let mut clients: HashMap<SocketAddr, (BufReader<TcpStream>, String)> = HashMap::new();
    let mut in_matchmaking: HashMap<String, SocketAddr> = HashMap::new();
    let mut in_game: HashMap<(String, String), (ChildStdin, BufReader<ChildStdout>, String)> =
        HashMap::new();

    loop {
        let mut to_remove = vec![];

        for (addr, (reader, line_buffer)) in clients.iter_mut() {
            match reader.read_line(line_buffer) {
                Ok(0) => {
                    to_remove.push(addr.clone());
                }
                Ok(_) => {
                    let line = line_buffer.trim();
                    reader.get_mut().set_nonblocking(false)?;
                    match Request::parse(line) {
                        Ok(Request::Input(_)) => {
                            // all clients here are not yet in a game, so we will ignore
                        }
                        Ok(Request::Register(name)) => {
                            println!("register {name}");
                            let ok = leaderboard.register(&name);
                            let response = if ok { &Response::Ok } else { &Response::Err };
                            write!(reader.get_mut(), "{}", response)?;
                        }
                        Ok(Request::Leaderboard) => {
                            println!("leaderboard");
                            let rows = leaderboard.rows();
                            let response = Response::Leaderboard(rows);
                            write!(reader.get_mut(), "{}", response)?;
                        }
                        Ok(Request::Matchmake(name)) => {
                            println!("matchmake {name}");
                            if !leaderboard.is_registered(&name) {
                                write!(reader.get_mut(), "{}", Response::Err)?;
                                continue;
                            }

                            write!(reader.get_mut(), "{}", Response::Queuing)?;

                            let elo = leaderboard.elo(&name).unwrap_or_default();

                            matchmaker.enqueue(QueuedBot {
                                username: name.to_string(),
                                elo,
                                queued_at: Instant::now(),
                            });

                            in_matchmaking.insert(name.to_string(), *addr);
                        }
                        Err(_) => {
                            // malformed line: all clients are not yet in a game, ignore
                        }
                    }
                    reader.get_mut().set_nonblocking(true)?;
                    line_buffer.clear();
                }
                Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => {
                    // Partial data keep going
                    continue;
                }
                Err(_) => todo!(),
            }
        }

        for remove in to_remove {
            clients.remove(&remove);
        }

        // while let Ok so we skip errors (including would block, which is important)
        while let Ok((stream, addr)) = listener.accept() {
            stream.set_nonblocking(true)?;
            clients.insert(addr, (BufReader::new(stream), String::new()));
        }

        // TODO: saving
        let pairings = matchmaker.take_pairs(Instant::now());
        for pairing in pairings {
            println!("starting match {pairing:?}");

            let (reader0, _) = clients
                .remove(&in_matchmaking.remove(&pairing.p0.username).unwrap())
                .unwrap();

            let (reader1, _) = clients
                .remove(&in_matchmaking.remove(&pairing.p1.username).unwrap())
                .unwrap();

            let stream0 = reader0.into_inner();
            let stream1 = reader1.into_inner();

            set_no_close_on_exec(&stream0)?;
            set_no_close_on_exec(&stream1)?;

            let mut child = std::process::Command::new(std::env::current_exe()?)
                .arg("--game-session")
                .args(["--p1-fd", &stream0.into_raw_fd().to_string()])
                .args(["--p2-fd", &stream1.into_raw_fd().to_string()])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?;

            let mut stdin = child.stdin.take().unwrap();
            let stdout = child.stdout.take().unwrap();
            set_nonblocking(&stdout)?;

            writeln!(stdin, "game_id")?;

            in_game.insert(
                (pairing.p0.username, pairing.p1.username),
                (stdin, BufReader::new(stdout), String::new()),
            );
        }

        for ((u0, u1), (stdin, stdout, line_buffer)) in in_game.iter_mut() {
            match stdout.read_line(line_buffer) {
                Ok(0) => {}
                Ok(_) => {
                    let (a, b) = line_buffer.split_once(" ").unwrap();
                    assert!(a == "GAMEOVER");
                    match b {
                        "0" => {
                            leaderboard.record_result(u0, u1, GameResult::Winner(0));
                        }
                        "1" => {
                            leaderboard.record_result(u0, u1, GameResult::Winner(1));
                        }
                        "DRAW" => {
                            leaderboard.record_result(u0, u1, GameResult::Draw);
                        }
                        "ERR" => {}
                        _ => panic!("doom"),
                    }

                    writeln!(stdin, "OK")?;
                }
                Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => {
                    // Partial data keep going
                    continue;
                }
                Err(_) => todo!(),
            }
        }

        thread::sleep(Duration::from_millis(1));
    }
}

struct GameSessionServer {
    readers: [BufReader<TcpStream>; 2],
}

pub fn run_game_session(args: &ServerArgs) -> io::Result<()> {
    eprintln!("subprocess started");
    let (config, tetrominoes) =
        load_resources(&args.resources).map_err(|e| io::Error::other(e.to_string()))?;

    let p1_stream = unsafe { TcpStream::from_raw_fd(args.p1_fd.unwrap()) };
    let p2_stream = unsafe { TcpStream::from_raw_fd(args.p2_fd.unwrap()) };

    let mut session_server = GameSessionServer {
        readers: [BufReader::new(p1_stream), BufReader::new(p2_stream)],
    };

    let mut game_id = String::new();
    io::stdin().read_line(&mut game_id)?;

    let seed: u64 = rand::random();

    let mut session = match GameSession::new(config, tetrominoes, seed, args.max_game_ticks) {
        Ok(session) => session,
        Err(e) => {
            eprintln!("game {game_id}: could not start: {e}");
            end_game(&mut session_server, None)?;
            return io::Result::Err(io::Error::other(e));
        }
    };

    let mut recorder = args
        .tick_stats
        .as_ref()
        .map(|_| TickRecorder::with_capacity(args.max_game_ticks));

    let result = play(&mut session, &mut session_server, seed, recorder.as_mut())?;

    end_game(&mut session_server, Some(result))?;

    write_game_files(
        args.trace_dir.as_deref(),
        args.tick_stats.as_deref(),
        &session,
        recorder.as_ref(),
        seed,
        &game_id,
    );

    Ok(())
}

// runs the tick loop until the game ends. doesn't wait, so if client doesn't
// return input in time just set as E
fn play(
    session: &mut GameSession,
    session_server: &mut GameSessionServer,
    seed: u64,
    mut recorder: Option<&mut TickRecorder>,
) -> io::Result<GameResult> {
    for (player, reader) in session_server.readers.iter_mut().enumerate() {
        let response = Response::GameStart { player, seed };
        write!(reader.get_mut(), "{}", response)?;
        // if .is_err() {
        //     return Some(GameResult::Winner(1 - player));
        // }
    }

    let start = Instant::now();
    for k in 1u32.. {
        // absolute deadlines, so a late tick does not push back every later one
        let deadline = start + TICK_PERIOD * k;

        // set non blocking so we can read until deadline
        for reader in session_server.readers.iter_mut() {
            reader.get_mut().set_nonblocking(true)?;
        }

        let mut line_buffers = [String::new(), String::new()];
        while Instant::now() < deadline {
            for (player, reader) in session_server.readers.iter_mut().enumerate() {
                match reader.read_line(&mut line_buffers[player]) {
                    Ok(0) => {
                        todo!("handle connection closed")
                    }
                    Ok(_) => {
                        // only accept inputs, skip everything else
                        if let Ok(Request::Input(action)) = Request::parse(&line_buffers[player]) {
                            session.submit_input(player, action);
                        }
                    }
                    Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => {
                        // Partial data keep going
                        continue;
                    }
                    Err(e) => return Err(e),
                }
            }
        }

        // set back to blocking so we can do writes
        for reader in session_server.readers.iter_mut() {
            reader.get_mut().set_nonblocking(false)?;
        }

        // timestamp first, before any other work this tick
        if let Some(recorder) = recorder.as_deref_mut() {
            recorder.record(Instant::now());
        }

        let report = match session.tick() {
            Ok(report) => report,
            Err(e) => {
                eprintln!("simulation error, ending game as a draw: {e}");
                return Ok(GameResult::Draw);
            }
        };

        let frame = Response::Frame {
            tick: report.tick,
            actions: report.applied,
        };

        for reader in session_server.readers.iter_mut() {
            write!(reader.get_mut(), "{}", frame)?;
            // if .is_err() {
            //     return GameResult::Winner(1 - player);
            // }
        }

        if let Some(result) = report.result {
            return Ok(result);
        }
    }

    unreachable!("the session ends the game by max_game_ticks")
}

// frees both players, sends GAMEOVER, and updates the leaderboard
// first sends GAMEOVER to parent process so it can clean up, then sends GAMEOVER to both players
fn end_game(session_server: &mut GameSessionServer, result: Option<GameResult>) -> io::Result<()> {
    let info = match result {
        Some(GameResult::Winner(0)) => "0",
        Some(GameResult::Winner(1)) => "1",
        Some(GameResult::Draw) => "DRAW",
        None | Some(GameResult::Winner(_)) => "ERR",
    };
    writeln!(io::stdout(), "GAMEOVER {info}")?; // tell parent process the game is done

    let mut response = String::new();
    io::stdin().read_line(&mut response)?;
    if response != "OK\n" {
        panic!("Bad response from parent process: {response}");
    }

    if let Some(result) = result {
        for (player, reader) in session_server.readers.iter_mut().enumerate() {
            let response = Response::GameOver(outcome_for(result, player));
            write!(reader.get_mut(), "{}", response)?;
        }
    }

    Ok(())
}

fn set_no_close_on_exec(stream: &TcpStream) -> io::Result<()> {
    let fd = stream.as_raw_fd();

    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags < 0 {
            return Err(io::Error::last_os_error());
        }

        let res = libc::fcntl(fd, libc::F_SETFL, flags & !libc::O_CLOEXEC);
        if res < 0 {
            return Err(io::Error::last_os_error());
        }
    }

    Ok(())
}

fn set_nonblocking(stdout: &ChildStdout) -> io::Result<()> {
    let fd = stdout.as_raw_fd();

    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags < 0 {
            return Err(io::Error::last_os_error());
        }

        let res = libc::fcntl(fd, libc::F_SETFL, flags & libc::O_NONBLOCK);
        if res < 0 {
            return Err(io::Error::last_os_error());
        }
    }

    Ok(())
}
