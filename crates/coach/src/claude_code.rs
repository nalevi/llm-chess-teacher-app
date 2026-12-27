//! Runs the user's own `claude` program, once per question.
//!
//! The user installs Claude Code and signs in there. This program never sees
//! their credentials, and makes sure that their subscription is used and not an
//! API key that happens to be set.

use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStderr, Command},
    sync::mpsc,
    time::timeout,
};

use crate::backend::{Answer, Backend, BackendError, Event, Prompt, ToolAccess};

const SERVER_NAME: &str = "chess";
const TOOL_PREFIX: &str = "mcp__chess__";
/// Rounds of tool calls before Claude has to stop.
const MAX_TURNS: &str = "12";
const EXIT_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone)]
pub struct ClaudeCode {
    pub program: PathBuf,
    /// Name or alias. `None` uses the default of the user's plan.
    pub model: Option<String>,
    /// For the whole answer, tool calls included.
    pub timeout: Duration,
}

impl ClaudeCode {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            model: None,
            timeout: Duration::from_secs(180),
        }
    }

    fn command(&self, system: &str, config: &Path, directory: &Path) -> Command {
        let mut command = Command::new(&self.program);
        command
            .args(["-p", "--output-format", "stream-json", "--verbose"])
            .arg("--include-partial-messages")
            .args(["--system-prompt", system])
            .arg("--mcp-config")
            .arg(config)
            .arg("--strict-mcp-config")
            // No built-in tools, and only ours without asking.
            .args(["--tools", ""])
            .args(["--allowedTools", "mcp__chess"])
            // Leave out the user's coding setup.
            .args(["--setting-sources", ""])
            .arg("--disable-slash-commands")
            .arg("--no-session-persistence")
            .args(["--max-turns", MAX_TURNS]);
        if let Some(model) = &self.model {
            command.args(["--model", model]);
        }
        command
            .env_clear()
            .envs(std::env::vars_os().filter(|(name, _)| keep_variable(name)))
            .current_dir(directory)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        command
    }

    async fn run(
        &self,
        prompt: &Prompt,
        files: &Files,
        events: &mpsc::Sender<Result<Event, BackendError>>,
    ) -> Result<Child, BackendError> {
        let mut child = self
            .command(&prompt.system, &files.config, &files.directory)
            .spawn()
            .map_err(|e| self.start_error(&e))?;
        let (Some(mut stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(BackendError::Failed("its output is not available".into()));
        };
        let last_words = tokio::spawn(last_line(stderr));
        // If it has already quit, its output explains why.
        let _ = stdin.write_all(prompt.question.as_bytes()).await;
        drop(stdin);

        let mut output = Output::default();
        let mut stdout = BufReader::new(stdout);
        let mut line = Vec::new();
        while !output.done {
            line.clear();
            match stdout.read_until(b'\n', &mut line).await {
                Ok(0) | Err(_) => {
                    // It may still run, and would then keep stderr open.
                    if timeout(EXIT_TIMEOUT, child.wait()).await.is_err() {
                        let _ = child.start_kill();
                    }
                    let reason = match timeout(EXIT_TIMEOUT, last_words).await {
                        Ok(Ok(Some(line))) => line,
                        _ => "it stopped without an answer".to_owned(),
                    };
                    return Err(BackendError::Failed(reason));
                }
                Ok(_) => {}
            }
            let Ok(message) = serde_json::from_slice(&line) else {
                continue;
            };
            for event in output.read(&message)? {
                if events.send(Ok(event)).await.is_err() {
                    return Ok(child);
                }
            }
        }
        Ok(child)
    }

    fn start_error(&self, error: &io::Error) -> BackendError {
        BackendError::Start {
            program: self.program.display().to_string(),
            reason: error.to_string(),
        }
    }
}

impl Backend for ClaudeCode {
    fn ask(&self, prompt: Prompt, tools: ToolAccess) -> Answer {
        let (tx, rx) = mpsc::channel(64);
        let backend = self.clone();
        let task = tokio::spawn(async move {
            let files = match Files::create(&tools) {
                Ok(files) => files,
                Err(error) => {
                    let _ = tx.send(Err(BackendError::Setup(error.to_string()))).await;
                    return;
                }
            };
            let result = timeout(backend.timeout, backend.run(&prompt, &files, &tx))
                .await
                .unwrap_or(Err(BackendError::Timeout(backend.timeout)));
            match result {
                Ok(mut child) => {
                    drop(tx);
                    let _ = timeout(EXIT_TIMEOUT, child.wait()).await;
                }
                Err(error) => {
                    let _ = tx.send(Err(error)).await;
                }
            }
        });
        Answer::new(rx, task)
    }
}

/// Files for one question, deleted afterwards.
struct Files {
    config: PathBuf,
    /// Empty, so that Claude finds no project here.
    directory: PathBuf,
    _parent: TempDir,
}

impl Files {
    fn create(tools: &ToolAccess) -> io::Result<Self> {
        // Only the user can read this directory. The token must not be an
        // argument, because other users can see those.
        let parent = tempfile::Builder::new().prefix("chess-coach-").tempdir()?;
        let config = parent.path().join("mcp.json");
        let content = json!({ "mcpServers": { SERVER_NAME: {
            "type": "http",
            "url": tools.url,
            "headers": { "Authorization": format!("Bearer {}", tools.token) },
        }}});
        std::fs::write(&config, content.to_string())?;
        let directory = parent.path().join("empty");
        std::fs::create_dir(&directory)?;
        Ok(Self {
            config,
            directory,
            _parent: parent,
        })
    }
}

/// Leaves out everything that could make Claude Code use an API key, another
/// provider or special settings.
fn keep_variable(name: &OsString) -> bool {
    let name = name.to_string_lossy().to_ascii_uppercase();
    matches!(
        name.as_str(),
        "CLAUDE_CONFIG_DIR" | "CLAUDE_CODE_OAUTH_TOKEN" | "CLAUDE_CODE_GIT_BASH_PATH"
    ) || !(name.starts_with("ANTHROPIC") || name.starts_with("CLAUDE"))
}

async fn last_line(stderr: ChildStderr) -> Option<String> {
    let mut lines = BufReader::new(stderr).lines();
    let mut last = None;
    while let Ok(Some(line)) = lines.next_line().await {
        if !line.trim().is_empty() {
            last = Some(line.trim().to_owned());
        }
    }
    last
}

/// Makes sense of the `stream-json` output, one message at a time.
#[derive(Debug, Default)]
struct Output {
    has_text: bool,
    /// Kind of the last API error, for example `rate_limit`.
    error: Option<String>,
    limit_reached: bool,
    limit_resets_at: Option<u64>,
    done: bool,
}

impl Output {
    fn read(&mut self, message: &Value) -> Result<Vec<Event>, BackendError> {
        match message["type"].as_str() {
            Some("system") if message["subtype"] == "init" => check_setup(message)?,
            Some("stream_event") => return Ok(self.partial(&message["event"])),
            Some("assistant") => return Ok(self.assistant(message)),
            Some("rate_limit_event") => {
                let info = &message["rate_limit_info"];
                self.limit_reached = info["status"] == "rejected";
                self.limit_resets_at = info["resetsAt"].as_u64();
            }
            Some("result") => return self.result(message),
            _ => {}
        }
        Ok(Vec::new())
    }

    fn partial(&mut self, event: &Value) -> Vec<Event> {
        let text = match event["type"].as_str() {
            // Text before and after a tool call belongs in separate paragraphs.
            Some("content_block_start")
                if event["content_block"]["type"] == "text" && self.has_text =>
            {
                "\n\n"
            }
            Some("content_block_delta") if event["delta"]["type"] == "text_delta" => {
                event["delta"]["text"].as_str().unwrap_or_default()
            }
            _ => "",
        };
        if text.is_empty() {
            return Vec::new();
        }
        self.has_text = true;
        vec![Event::Text(text.to_owned())]
    }

    /// Complete messages repeat the text, but only they have whole tool calls.
    fn assistant(&mut self, message: &Value) -> Vec<Event> {
        if let Some(error) = message["error"].as_str() {
            self.error = Some(error.to_owned());
        }
        let content = message["message"]["content"].as_array();
        content
            .into_iter()
            .flatten()
            .filter(|block| block["type"] == "tool_use")
            .filter_map(|block| {
                let name = block["name"].as_str()?;
                Some(Event::ToolCall {
                    name: name.strip_prefix(TOOL_PREFIX).unwrap_or(name).to_owned(),
                    input: block["input"].clone(),
                })
            })
            .collect()
    }

    fn result(&mut self, message: &Value) -> Result<Vec<Event>, BackendError> {
        self.done = true;
        let text = message["result"].as_str().unwrap_or_default();
        // `subtype` says "success" even when the request failed.
        if message["is_error"] == true {
            return Err(self.failure(message, text));
        }
        if self.has_text {
            return Ok(Vec::new());
        }
        if text.is_empty() {
            return Err(BackendError::Failed("the answer was empty".into()));
        }
        Ok(vec![Event::Text(text.to_owned())])
    }

    fn failure(&self, message: &Value, text: &str) -> BackendError {
        match self.error.as_deref() {
            Some("authentication_failed") => return BackendError::NotSignedIn,
            Some("rate_limit") => {}
            _ if self.limit_reached => {}
            _ => {
                let reason = if text.is_empty() {
                    message["subtype"].as_str().unwrap_or("unknown error")
                } else {
                    text
                };
                return BackendError::Failed(reason.to_owned());
            }
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        BackendError::LimitReached {
            resets_in: self
                .limit_resets_at
                .zip(now.ok())
                .and_then(|(at, now)| at.checked_sub(now.as_secs()))
                .map(Duration::from_secs),
        }
    }
}

/// The first message says what Claude Code is about to work with. It comes
/// before anything is sent to the LLM.
fn check_setup(init: &Value) -> Result<(), BackendError> {
    match init["apiKeySource"].as_str() {
        Some("none") => {}
        Some(source) => return Err(BackendError::ApiKeyInUse(source.to_owned())),
        // Better no answer than one that is billed without notice.
        None => {
            return Err(BackendError::Failed(
                "Claude Code did not say whether it uses an API key".into(),
            ));
        }
    }
    let connected = init["mcp_servers"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|s| s["name"] == SERVER_NAME && s["status"] == "connected");
    if !connected {
        return Err(BackendError::ToolsUnavailable);
    }
    let unexpected: Vec<String> = init["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|name| !name.starts_with(TOOL_PREFIX))
        .map(str::to_owned)
        .collect();
    if unexpected.is_empty() {
        Ok(())
    } else {
        Err(BackendError::UnexpectedTools(unexpected))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn init() -> Value {
        json!({
            "type": "system", "subtype": "init", "apiKeySource": "none",
            "tools": ["mcp__chess__get_position"],
            "mcp_servers": [{ "name": "chess", "status": "connected" }],
        })
    }

    #[test]
    fn accepts_the_expected_setup_only() {
        assert_eq!(check_setup(&init()), Ok(()));

        let mut key = init();
        key["apiKeySource"] = "ANTHROPIC_API_KEY".into();
        assert_eq!(
            check_setup(&key),
            Err(BackendError::ApiKeyInUse("ANTHROPIC_API_KEY".into()))
        );
        let mut silent = init();
        silent.as_object_mut().unwrap().remove("apiKeySource");
        assert!(matches!(check_setup(&silent), Err(BackendError::Failed(_))));
        let mut failed = init();
        failed["mcp_servers"][0]["status"] = "failed".into();
        assert_eq!(check_setup(&failed), Err(BackendError::ToolsUnavailable));
        let mut tools = init();
        tools["tools"] = json!(["mcp__chess__get_position", "Bash"]);
        assert_eq!(
            check_setup(&tools),
            Err(BackendError::UnexpectedTools(vec!["Bash".into()]))
        );
    }

    #[test]
    fn separates_text_around_tool_calls() {
        let start = json!({ "type": "stream_event", "event": {
            "type": "content_block_start", "content_block": { "type": "text", "text": "" } } });
        let delta = |t: &str| {
            json!({ "type": "stream_event", "event": {
                "type": "content_block_delta", "delta": { "type": "text_delta", "text": t } } })
        };
        let mut output = Output::default();
        let mut text = String::new();
        for message in [
            &start,
            &delta("Let me "),
            &delta("look."),
            &start,
            &delta("Yes."),
        ] {
            for event in output.read(message).unwrap() {
                let Event::Text(t) = event else { panic!() };
                text.push_str(&t);
            }
        }
        assert_eq!(text, "Let me look.\n\nYes.");
        // The result repeats the text, which must not be shown twice.
        let result = json!({ "type": "result", "is_error": false, "result": "Yes." });
        assert_eq!(output.read(&result), Ok(vec![]));
        assert!(output.done);
    }

    #[test]
    fn recognises_failures_that_call_themselves_success() {
        let fail = |error: Option<&str>, limit: Option<&str>| {
            let mut output = Output::default();
            if let Some(status) = limit {
                let info = json!({ "status": status, "resetsAt": 1 });
                let message = json!({ "type": "rate_limit_event", "rate_limit_info": info });
                output.read(&message).unwrap();
            }
            if let Some(error) = error {
                let message = json!({ "type": "assistant", "error": error,
                    "message": { "content": [{ "type": "text", "text": "oops" }] } });
                assert_eq!(output.read(&message), Ok(vec![]));
            }
            output
                .read(
                    &json!({ "type": "result", "subtype": "success", "is_error": true,
                    "result": "oops" }),
                )
                .unwrap_err()
        };
        assert_eq!(
            fail(Some("authentication_failed"), None),
            BackendError::NotSignedIn
        );
        let limit = BackendError::LimitReached { resets_in: None };
        assert_eq!(fail(Some("rate_limit"), None), limit);
        assert_eq!(fail(None, Some("rejected")), limit);
        assert_eq!(
            fail(Some("model_not_found"), Some("allowed")),
            BackendError::Failed("oops".into())
        );
    }

    #[test]
    fn keeps_api_keys_away_from_claude() {
        for name in [
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN",
            "anthropic_base_url",
            "CLAUDE_CODE_USE_BEDROCK",
            "CLAUDECODE",
        ] {
            assert!(!keep_variable(&name.into()), "{name}");
        }
        for name in [
            "PATH",
            "HOME",
            "CLAUDE_CONFIG_DIR",
            "CLAUDE_CODE_OAUTH_TOKEN",
        ] {
            assert!(keep_variable(&name.into()), "{name}");
        }
    }
}
