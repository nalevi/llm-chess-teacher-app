//! A scripted UCI engine for tests.
//!
//! It is stricter than real engines: any command that is not allowed in the
//! current state is written to the log as `VIOLATION` and ends the process.
//!
//! Usage: `fake-engine <mode> <log file>`
//!
//! | Mode | Behaviour |
//! |---|---|
//! | `normal` | Well behaved |
//! | `minimal` | Has no options at all |
//! | `slow-stop` | Keeps sending output for a while after `stop` |
//! | `ignore-stop` | Never answers `stop` |
//! | `crash-once` | Exits during the first search ever, using the log to remember |
//! | `crash-always` | Exits during every search |
//! | `silent` | Never answers the handshake |
//! | `silent-restart` | Like `crash-once`, but never answers the handshake again |
//! | `not-uci` | Prints text and ignores the handshake |

use std::{
    fs::OpenOptions,
    io::{BufRead, Write},
    sync::mpsc::{Receiver, RecvTimeoutError, channel},
    thread,
    time::{Duration, Instant},
};

use chess_core::GamePosition;

struct Fake {
    mode: String,
    log_path: String,
    multipv: usize,
    position: GamePosition,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut fake = Fake {
        mode: args[1].clone(),
        log_path: args[2].clone(),
        multipv: 1,
        position: GamePosition::new(),
    };

    if fake.mode == "not-uci" {
        println!("hello, I am not a chess engine");
        return;
    }

    let (tx, commands) = channel();
    thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                return;
            }
        }
    });

    while let Ok(command) = commands.recv() {
        fake.log(&command);
        let words: Vec<&str> = command.split_whitespace().collect();
        match words[0] {
            "uci" if fake.is_silent() => {}
            "uci" => fake.introduce(),
            "isready" => println!("readyok"),
            "setoption" => {
                if words[2] == "MultiPV" {
                    fake.multipv = words[4].parse().unwrap();
                }
            }
            "position" => fake.set_position(&words),
            "go" => fake.search(&words, &commands),
            "quit" => return,
            other => fake.violation(&format!("{other} while idle")),
        }
    }
}

impl Fake {
    fn is_silent(&self) -> bool {
        let searched = || {
            std::fs::read_to_string(&self.log_path)
                .unwrap()
                .contains("go ")
        };
        self.mode == "silent" || (self.mode == "silent-restart" && searched())
    }

    fn introduce(&self) {
        println!("id name Fake Engine");
        println!("id author Tests");
        if self.mode != "minimal" {
            println!("option name Threads type spin default 1 min 1 max 2");
            println!("option name Hash type spin default 16 min 1 max 64");
            println!("option name MultiPV type spin default 1 min 1 max 5");
            println!("option name UCI_ShowWDL type check default false");
        }
        println!("uciok");
    }

    fn set_position(&mut self, words: &[&str]) {
        let moves_at = words.iter().position(|w| *w == "moves");
        let end = moves_at.unwrap_or(words.len());
        self.position = match words[1] {
            "startpos" => GamePosition::new(),
            _ => GamePosition::from_fen(&words[2..end].join(" ")).unwrap(),
        };
        if let Some(i) = moves_at {
            self.position.play_all(&words[i + 1..].join(" ")).unwrap();
        }
    }

    /// Reports the first legal moves with made-up scores, one depth every 5 ms.
    fn search(&self, go: &[&str], commands: &Receiver<String>) {
        let first_search = self.log_text().matches("\ngo ").count() == 1;
        let value = |key: &str| {
            let i = go.iter().position(|w| *w == key)?;
            go[i + 1].parse::<u64>().ok()
        };
        let end = value("movetime").map(|ms| Instant::now() + Duration::from_millis(ms));
        let max_depth = value("depth").unwrap_or(u64::MAX);
        let mut stop_at = None;

        for depth in 1.. {
            self.report(depth);
            if depth == 3
                && (self.mode == "crash-always"
                    || (first_search && matches!(&*self.mode, "crash-once" | "silent-restart")))
            {
                println!("info string CRITICAL ERROR: scripted crash");
                std::process::exit(3);
            }
            let now = Instant::now();
            if depth >= max_depth || end.is_some_and(|t| now >= t) {
                break;
            }
            if stop_at.is_some_and(|t| now >= t) {
                break;
            }
            match commands.recv_timeout(Duration::from_millis(5)) {
                Ok(command) => {
                    self.log(&command);
                    match command.as_str() {
                        "stop" if self.mode == "ignore-stop" => {}
                        "stop" if self.mode == "slow-stop" => {
                            stop_at = Some(now + Duration::from_millis(150));
                        }
                        "stop" => break,
                        "quit" => std::process::exit(0),
                        other => self.violation(&format!("{other} during a search")),
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => std::process::exit(0),
            }
        }
        self.log("bestmove");
        println!("bestmove a1a1");
    }

    fn report(&self, depth: u64) {
        let legal = self.position.legal_moves();
        for (i, san) in legal.iter().take(self.multipv).enumerate() {
            let mut next = self.position.clone();
            next.play(san).unwrap();
            let command = next.uci_command();
            let uci = command.rsplit(' ').next().unwrap();
            let multipv = match self.mode.as_str() {
                "minimal" => String::new(),
                _ => format!("multipv {} ", i + 1),
            };
            println!(
                "info depth {depth} {multipv}score cp {} nodes {} nps 1000 pv {uci}",
                50 - 10 * i as i64,
                depth * 100,
            );
        }
    }

    fn log(&self, line: &str) {
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.log_path)
            .unwrap();
        writeln!(file, "{line}").unwrap();
    }

    fn log_text(&self) -> String {
        std::fs::read_to_string(&self.log_path).unwrap_or_default()
    }

    fn violation(&self, what: &str) -> ! {
        self.log(&format!("VIOLATION: {what}"));
        std::process::exit(4);
    }
}
