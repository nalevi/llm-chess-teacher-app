//! One engine process and its handshake. Knows how to talk to an engine, but
//! not what to analyse; that is the scheduler's job.

use std::{io, path::PathBuf, process::Stdio, time::Duration};

use chess_core::GamePosition;
use thiserror::Error;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    sync::mpsc,
    time::timeout,
};

use crate::protocol::{EngineOption, Message, parse};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// Longer, because engines may load networks or tablebases here.
const READY_TIMEOUT: Duration = Duration::from_secs(30);
const EXIT_TIMEOUT: Duration = Duration::from_secs(1);

#[derive(Debug, Clone)]
pub struct EngineConfig {
    pub path: PathBuf,
    pub args: Vec<String>,
    pub threads: u32,
    pub hash_mb: u32,
    /// Extra UCI options, set after the standard ones.
    pub options: Vec<(String, String)>,
}

impl EngineConfig {
    /// Defaults that leave room for the rest of the system: half the cores, at
    /// most four.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        Self {
            path: path.into(),
            args: Vec::new(),
            threads: (cores / 2).clamp(1, 4) as u32,
            hash_mb: 256,
            options: Vec::new(),
        }
    }
}

/// How the engine introduced itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EngineInfo {
    pub name: String,
    pub author: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum EngineError {
    #[error("could not start the engine {path}: {reason}")]
    Start { path: String, reason: String },
    #[error("{0} did not answer like a UCI engine")]
    NotUci(String),
    #[error("the engine has no option named \"{0}\"")]
    UnknownOption(String),
    #[error("the value for engine option \"{0}\" is not valid")]
    InvalidOption(String),
    #[error("the engine stopped responding")]
    Unresponsive,
    #[error("the engine exited unexpectedly: {0}")]
    Exited(String),
}

/// When a search ends by itself. `None` means it runs until stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SearchLimit {
    pub time: Duration,
    pub depth: Option<u32>,
}

pub(crate) struct Engine {
    child: Child,
    stdin: ChildStdin,
    messages: mpsc::Receiver<Message>,
    options: Vec<EngineOption>,
    info: EngineInfo,
    multipv: u32,
    /// The engine's most recent free text, used to explain a crash.
    last_text: Option<String>,
}

impl Engine {
    pub async fn start(config: &EngineConfig) -> Result<Self, EngineError> {
        let path = config.path.display().to_string();
        let start_error = |e: io::Error| EngineError::Start {
            path: path.clone(),
            reason: e.to_string(),
        };

        let mut command = Command::new(&config.path);
        command
            .args(&config.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn().map_err(start_error)?;
        let stdin = child.stdin.take().expect("stdin is piped");
        let stdout = child.stdout.take().expect("stdout is piped");

        let (tx, messages) = mpsc::channel(1024);
        tokio::spawn(read_messages(stdout, tx));

        let mut engine = Self {
            child,
            stdin,
            messages,
            options: Vec::new(),
            info: EngineInfo::default(),
            multipv: 1,
            last_text: None,
        };
        match timeout(HANDSHAKE_TIMEOUT, engine.handshake()).await {
            Ok(Ok(())) => {}
            // Any program that is not an engine ends up here.
            Ok(Err(EngineError::Exited(_))) | Err(_) => return Err(EngineError::NotUci(path)),
            Ok(Err(e)) => return Err(e),
        }
        engine.configure(config).await?;
        Ok(engine)
    }

    pub fn info(&self) -> &EngineInfo {
        &self.info
    }

    /// How many lines the engine will report when asked for `wanted`.
    pub fn supported_lines(&self, wanted: u32) -> u32 {
        let max = self
            .option("MultiPV")
            .and_then(|o| o.range)
            .map_or(1, |(_, max)| u32::try_from(max).unwrap_or(1));
        wanted.clamp(1, max.max(1))
    }

    /// The next message, or `None` when the process has closed its output.
    pub async fn next_message(&mut self) -> Option<Message> {
        let message = self.messages.recv().await?;
        if let Message::InfoString(text) = &message {
            self.last_text = Some(text.clone());
        }
        Some(message)
    }

    /// Starts a search. The previous one must have ended with `bestmove`.
    pub async fn go(
        &mut self,
        position: &GamePosition,
        lines: u32,
        limit: Option<SearchLimit>,
    ) -> Result<(), EngineError> {
        if lines != self.multipv {
            self.send(&format!("setoption name MultiPV value {lines}"))
                .await?;
            self.multipv = lines;
        }
        self.send(&position.uci_command()).await?;
        // Also discards anything left over from earlier commands.
        self.wait_ready().await?;
        let go = match limit {
            None => "go infinite".to_owned(),
            Some(limit) => {
                let mut go = format!("go movetime {}", limit.time.as_millis().max(1));
                if let Some(depth) = limit.depth {
                    go.push_str(&format!(" depth {depth}"));
                }
                go
            }
        };
        self.send(&go).await
    }

    pub async fn stop(&mut self) -> Result<(), EngineError> {
        self.send("stop").await
    }

    /// Asks the engine to quit, then makes sure it is gone.
    pub async fn quit(mut self) {
        let _ = self.send("quit").await;
        if timeout(EXIT_TIMEOUT, self.child.wait()).await.is_err() {
            let _ = self.child.kill().await;
        }
    }

    /// Explains why the output ended.
    pub async fn exit_error(&mut self) -> EngineError {
        let status = match timeout(EXIT_TIMEOUT, self.child.wait()).await {
            Ok(Ok(status)) => status.to_string(),
            _ => "it closed its output".to_owned(),
        };
        EngineError::Exited(match self.last_text.take() {
            Some(text) => format!("{status}; last message: {text}"),
            None => status,
        })
    }

    async fn handshake(&mut self) -> Result<(), EngineError> {
        self.send("uci").await?;
        loop {
            match self.next_message().await {
                Some(Message::IdName(name)) => self.info.name = name,
                Some(Message::IdAuthor(author)) => self.info.author = author,
                Some(Message::Option(option)) => self.options.push(option),
                Some(Message::UciOk) => return Ok(()),
                Some(_) => {}
                None => return Err(self.exit_error().await),
            }
        }
    }

    async fn configure(&mut self, config: &EngineConfig) -> Result<(), EngineError> {
        // Not every engine has these, so missing ones are skipped.
        for (name, value) in [("Threads", config.threads), ("Hash", config.hash_mb)] {
            if let Some(option) = self.option(name) {
                let value = match option.range {
                    Some((min, max)) if min <= max => i64::from(value).clamp(min, max),
                    _ => i64::from(value),
                };
                self.send(&format!("setoption name {name} value {value}"))
                    .await?;
            }
        }
        if self.option("UCI_ShowWDL").is_some() {
            self.send("setoption name UCI_ShowWDL value true").await?;
        }
        for (name, value) in &config.options {
            // The scheduler controls this one per search.
            if name.eq_ignore_ascii_case("MultiPV") || value.contains(['\n', '\r']) {
                return Err(EngineError::InvalidOption(name.clone()));
            }
            // Send the engine's own spelling, never the user's text.
            let Some(known) = self.option(name).map(|o| o.name.clone()) else {
                return Err(EngineError::UnknownOption(name.clone()));
            };
            self.send(&format!("setoption name {known} value {value}"))
                .await?;
        }
        self.wait_ready().await
    }

    /// UCI option names are not case sensitive.
    fn option(&self, name: &str) -> Option<&EngineOption> {
        self.options
            .iter()
            .find(|o| o.name.eq_ignore_ascii_case(name))
    }

    async fn wait_ready(&mut self) -> Result<(), EngineError> {
        self.send("isready").await?;
        let ready = timeout(READY_TIMEOUT, async {
            loop {
                match self.next_message().await {
                    Some(Message::ReadyOk) => return true,
                    Some(_) => {}
                    None => return false,
                }
            }
        })
        .await;
        match ready {
            Ok(true) => Ok(()),
            Ok(false) => Err(self.exit_error().await),
            Err(_) => Err(EngineError::Unresponsive),
        }
    }

    async fn send(&mut self, command: &str) -> Result<(), EngineError> {
        debug_assert!(!command.contains('\n'));
        let line = format!("{command}\n");
        // An engine that stops reading must not block the app.
        match timeout(READY_TIMEOUT, async {
            self.stdin.write_all(line.as_bytes()).await?;
            self.stdin.flush().await
        })
        .await
        {
            Ok(Ok(())) => Ok(()),
            Ok(Err(_)) => {
                // Read what is left, it may say why the engine quit.
                let drain = async { while self.next_message().await.is_some() {} };
                let _ = timeout(EXIT_TIMEOUT, drain).await;
                Err(self.exit_error().await)
            }
            Err(_) => Err(EngineError::Unresponsive),
        }
    }
}

async fn read_messages(stdout: ChildStdout, tx: mpsc::Sender<Message>) {
    let mut reader = BufReader::new(stdout);
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line).await {
            Ok(0) | Err(_) => return,
            Ok(_) => {
                // Author names are not always valid UTF-8.
                let message = parse(&String::from_utf8_lossy(&line));
                if message != Message::Other && tx.send(message).await.is_err() {
                    return;
                }
            }
        }
    }
}
