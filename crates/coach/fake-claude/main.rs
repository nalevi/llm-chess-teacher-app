//! A scripted stand-in for Claude Code, so that tests need no account.
//!
//! It checks how it was started and ends with an error message if anything is
//! not as expected. Its messages are shortened copies of what Claude Code
//! 2.1.352 really prints.
//!
//! The last question chooses the behaviour with a word such as `MODE:crash`:
//!
//! | Mode | Behaviour |
//! |---|---|
//! | none | Calls a tool, then answers in several pieces |
//! | `earlier` | Says how many earlier questions it was told about |
//! | `whole` | Sends the answer only with the final message |
//! | `api-key` | Reports that it would use an API key |
//! | `bad-token` | Uses a wrong token for the tools |
//! | `extra-tool` | Reports a tool that is not ours |
//! | `signed-out`, `limit`, `no-model` | Fails like Claude Code does |
//! | `crash` | Prints an error and exits in the middle of a line |
//! | `mute` | Prints an error and closes its output, but keeps running (Unix) |
//! | `hang:<file>` | Starts an answer, then only keeps writing to the file |

use std::{
    io::{Read, Write},
    net::TcpStream,
    path::Path,
    process::exit,
    thread::sleep,
    time::Duration,
};

use serde_json::{Value, json};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let config = check_start(&args);
    let mut prompt = String::new();
    std::io::stdin().read_to_string(&mut prompt).unwrap();
    for part in [
        "FEN: ",
        "Best lines:",
        "Facts about the board",
        "The player asks:",
    ] {
        expect(
            prompt.contains(part),
            &format!("no \"{part}\" in the prompt"),
        );
    }
    let mode = prompt
        .rsplit_once("MODE:")
        .map_or("", |(_, rest)| rest.lines().next().unwrap());

    let server = &config["mcpServers"]["chess"];
    let url = server["url"].as_str().unwrap();
    let mut token = server["headers"]["Authorization"].as_str().unwrap();
    if mode == "bad-token" {
        token = "Bearer wrong";
    }
    let tools = call(url, token, "tools/list", &json!({}));
    let mut names = vec!["mcp__chess__get_position"];
    if mode == "extra-tool" {
        names.push("Bash");
    }
    say(&json!({
        "type": "system", "subtype": "init", "tools": names,
        "mcp_servers": [{
            "name": "chess",
            "status": if tools.is_some() { "connected" } else { "failed" },
        }],
        "apiKeySource": if mode == "api-key" { "ANTHROPIC_API_KEY" } else { "none" },
    }));

    match mode {
        "signed-out" => fail("authentication_failed", "Not logged in"),
        "no-model" => fail(
            "model_not_found",
            "There's an issue with the selected model",
        ),
        "limit" => {
            say(&json!({ "type": "rate_limit_event", "rate_limit_info": {
                "status": "rejected", "resetsAt": 4_102_444_800_u64 } }));
            fail("rate_limit", "You've hit your limit");
        }
        "earlier" => {
            let earlier = prompt.matches("the player asked:").count();
            return finish(&format!("Earlier questions: {earlier}."));
        }
        "whole" => return finish("All at once: [[e4]]."),
        _ => {}
    }

    let input = json!({ "lines": ["e4"] });
    say(&json!({ "type": "assistant", "message": { "content": [
        { "type": "tool_use", "name": "mcp__chess__analyze_moves", "input": input } ] } }));
    let params = json!({ "name": "analyze_moves", "arguments": input });
    let result = call(url, token, "tools/call", &params).unwrap();
    expect(result.contains("After 1. e4"), &result);

    // Not everything on standard output is a message.
    println!("a stray line");
    text_block(&["Play [", "[e4 e", "5]] and not [[Ke", "2]]."]);
    if mode == "mute" {
        eprintln!("something broke");
        // Only the shell can close standard output without unsafe code here.
        // It takes the place of this process and keeps standard error open.
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            let error = std::process::Command::new("sh")
                .args(["-c", "exec sleep 60 >&-"])
                .exec();
            expect(false, &error.to_string());
        }
    }
    if mode == "crash" {
        text_block(&["Then [[e4"]);
        eprintln!("something broke");
        exit(1);
    }
    if let Some(file) = mode.strip_prefix("hang:") {
        loop {
            let mut file = std::fs::File::options()
                .create(true)
                .append(true)
                .open(file)
                .unwrap();
            file.write_all(b".").unwrap();
            sleep(Duration::from_millis(20));
        }
    }
    text_block(&["Good luck!"]);
    finish("Good luck!");
}

/// Returns the MCP configuration.
fn check_start(args: &[String]) -> Value {
    let value = |name: &str| {
        let i = args.iter().position(|a| a == name);
        expect(i.is_some(), &format!("{name} is missing"));
        args[i.unwrap() + 1].as_str()
    };
    for flag in [
        "-p",
        "--verbose",
        "--include-partial-messages",
        "--strict-mcp-config",
        "--disable-slash-commands",
        "--no-session-persistence",
    ] {
        expect(
            args.iter().any(|a| a == flag),
            &format!("{flag} is missing"),
        );
    }
    expect(
        !args.iter().any(|a| a == "--bare"),
        "--bare ignores the login",
    );
    expect(value("--output-format") == "stream-json", "output format");
    expect(value("--tools").is_empty(), "built-in tools are on");
    expect(value("--setting-sources").is_empty(), "settings are loaded");
    expect(value("--allowedTools") == "mcp__chess", "allowed tools");
    expect(value("--system-prompt").contains("chess coach"), "prompt");

    let here = std::env::current_dir().unwrap();
    expect(
        here.read_dir().unwrap().next().is_none(),
        "directory not empty",
    );
    for (name, _) in std::env::vars() {
        expect(name != "ANTHROPIC_API_KEY", "an API key was passed on");
    }

    let path = Path::new(value("--mcp-config"));
    let config = std::fs::read_to_string(path).unwrap();
    let config: Value = serde_json::from_str(&config).unwrap();
    let authorization = &config["mcpServers"]["chess"]["headers"]["Authorization"];
    let token = authorization
        .as_str()
        .unwrap()
        .trim_start_matches("Bearer ");
    expect(
        !args.iter().any(|a| a.contains(token)),
        "others can see the token",
    );
    config
}

/// One request to the tool server. `None` if it is refused.
fn call(url: &str, authorization: &str, method: &str, params: &Value) -> Option<String> {
    let (host, path) = url.strip_prefix("http://")?.split_once('/')?;
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
    let body = body.to_string();
    let mut stream = TcpStream::connect(host).unwrap();
    write!(
        stream,
        "POST /{path} HTTP/1.1\r\nHost: {host}\r\nAuthorization: {authorization}\r\n\
         Content-Type: application/json\r\nAccept: application/json, text/event-stream\r\n\
         Connection: close\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response.starts_with("HTTP/1.1 200").then_some(response)
}

fn text_block(pieces: &[&str]) {
    let event = |event: Value| say(&json!({ "type": "stream_event", "event": event }));
    event(json!({ "type": "content_block_start",
        "content_block": { "type": "text", "text": "" } }));
    for piece in pieces {
        event(json!({ "type": "content_block_delta",
            "delta": { "type": "text_delta", "text": piece } }));
    }
    let text = pieces.concat();
    say(&json!({ "type": "assistant", "message": { "content": [
        { "type": "text", "text": text } ] } }));
}

fn finish(text: &str) {
    say(&json!({ "type": "result", "subtype": "success", "is_error": false, "result": text }));
}

fn fail(error: &str, text: &str) -> ! {
    say(
        &json!({ "type": "assistant", "error": error, "message": { "content": [
        { "type": "text", "text": text } ] } }),
    );
    say(&json!({ "type": "result", "subtype": "success", "is_error": true, "result": text }));
    exit(1);
}

fn say(message: &Value) {
    println!("{message}");
}

fn expect(ok: bool, problem: &str) {
    if !ok {
        eprintln!("fake-claude: {problem}");
        exit(2);
    }
}
