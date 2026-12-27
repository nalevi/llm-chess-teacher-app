//! Uses the tools through a real MCP client over HTTP, with the scripted engine.
//! That engine gives the first legal move in alphabetical order +0.50 for the
//! side to move.

mod common;

use std::{
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
    time::Duration,
};

use chess_core::GamePosition;
use coach::{Question, Ticket, ToolServer};
use common::{Client, after};
use serde_json::{Value, json};
use uci::{Analyzer, EngineConfig};

struct Setup {
    analyzer: Analyzer,
    server: ToolServer,
    log: PathBuf,
}

impl Setup {
    async fn new(mode: &str) -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let log = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("tools-{n}.log"));
        let _ = std::fs::remove_file(&log);
        let mut config = EngineConfig::new(env!("CARGO_BIN_EXE_coach-fake-engine"));
        config.args = vec![mode.to_owned(), log.display().to_string()];
        Self {
            analyzer: Analyzer::start(config).await.unwrap(),
            server: ToolServer::start().await.unwrap(),
            log,
        }
    }

    fn open(&self, position: GamePosition) -> Ticket {
        let mut question = Question::new(position, self.analyzer.clone());
        question.analysis_time = Duration::from_millis(60);
        question.what_if_time = Duration::from_millis(30);
        self.server.open(question).unwrap()
    }

    async fn ask(&self, position: GamePosition) -> (Client, Ticket) {
        let ticket = self.open(position);
        (Client::connect(&self.server, ticket.token()).await, ticket)
    }

    fn engine_log(&self) -> String {
        let log = std::fs::read_to_string(&self.log).unwrap_or_default();
        assert!(!log.contains("VIOLATION"), "{log}");
        log
    }
}

#[tokio::test]
async fn offers_exactly_the_planned_tools() {
    let setup = Setup::new("normal").await;
    let (client, _ticket) = setup.ask(GamePosition::new()).await;
    assert_eq!(
        client.tool_names().await,
        [
            "analyze_moves",
            "get_analysis",
            "get_position",
            "get_position_facts",
            "get_threat"
        ]
    );
}

#[tokio::test]
async fn describes_the_position() {
    let setup = Setup::new("normal").await;
    let (client, _ticket) = setup.ask(after("e4 e5 Nf3")).await;
    let (text, error) = client.call("get_position", Value::Null).await;
    assert!(!error);
    assert!(text.contains("Black to move."), "{text}");
    assert!(text.contains("Moves so far: 1. e4 e5 2. Nf3"), "{text}");
    assert!(text.contains("White: king e1, queen d1, rook a1 h1, bishop c1 f1, knight b1 f3, pawn a2 b2 c2 d2 f2 g2 h2 e4"), "{text}");
    assert!(text.contains("Nc6"), "{text}");

    let (text, _) = client.call("get_position_facts", Value::Null).await;
    assert!(
        text.contains("- White threatens") || text.contains("Black's pawn on e5"),
        "{text}"
    );
}

#[tokio::test]
async fn reports_the_analysis_from_whites_view() {
    let setup = Setup::new("normal").await;
    let (client, _ticket) = setup.ask(after("e4")).await;
    let (text, error) = client.call("get_analysis", Value::Null).await;
    assert!(!error);
    // +0.50 for Black, who is to move.
    assert!(text.contains("-0.50 (Black is slightly better)"), "{text}");
    assert!(
        text.contains("1. -0.50 (Black is slightly better): 1... Na6"),
        "{text}"
    );
    assert!(text.contains("\n3. "), "{text}");
}

#[tokio::test]
async fn tries_out_moves_and_lines() {
    let setup = Setup::new("normal").await;
    let (client, _ticket) = setup.ask(GamePosition::new()).await;
    let (text, error) = client.analyze(&["e4", "1. d4 d5 2. c4"]).await;
    assert!(!error);
    assert!(
        text.contains("After 1. e4:\nEvaluation and best reply: -0.50"),
        "{text}"
    );
    // The scripted engine says +0.50 before and -0.50 after.
    assert!(
        text.contains("About 1.0 pawns worse for White than the engine's best move, Na3."),
        "{text}"
    );
    assert!(text.contains("After 1. d4 d5 2. c4:"), "{text}");
    assert!(text.contains("White's pawn on c4 is undefended"), "{text}");
    // The game itself has not moved.
    let (text, _) = client.call("get_position", Value::Null).await;
    assert!(text.contains("White to move."), "{text}");
    setup.engine_log();
}

#[tokio::test]
async fn mistakes_come_with_help() {
    let setup = Setup::new("normal").await;
    let (client, _ticket) = setup.ask(GamePosition::new()).await;

    let (text, error) = client.analyze(&["Ke2"]).await;
    assert!(error && text.contains("legal moves: Na3, Nc3"), "{text}");
    let (text, error) = client.analyze(&["e4 e5 Ke3"]).await;
    assert!(
        error && text.starts_with("After 1. e4 e5: Ke3 is not legal"),
        "{text}"
    );
    // One bad line does not spoil the others.
    let (text, error) = client.analyze(&["e4", "banana"]).await;
    assert!(
        !error && text.contains("\"banana\" is not a move"),
        "{text}"
    );

    assert!(client.analyze(&[]).await.1);
    assert!(client.analyze(&[""]).await.1);
    assert!(client.analyze(&["e4"; 5]).await.1);
    let long = "Nf3 Nf6 Ng1 Ng8 ".repeat(6);
    let (text, error) = client.analyze(&[&long]).await;
    assert!(error && text.contains("at most 20 moves"), "{text}");

    let (text, error) = client.call("analyze_moves", json!({})).await;
    assert!(error && text.contains("lines"), "{text}");
    // Nothing invalid has reached the engine.
    let log = setup.engine_log();
    assert!(!log.contains("banana") && !log.contains("e1e2"), "{log}");
}

#[tokio::test]
async fn shows_what_the_opponent_threatens() {
    let setup = Setup::new("normal").await;
    let (client, _ticket) = setup.ask(after("e4 e5")).await;
    let (text, error) = client.call("get_threat", Value::Null).await;
    assert!(!error);
    assert!(
        text.starts_with("If White passed, Black's best move would be Ba3."),
        "{text}"
    );

    let (client, _ticket) = setup.ask(after("e4 f6 d4 g5 Qh5")).await;
    // That is mate, so there is nothing left to threaten.
    let (text, _) = client.call("get_threat", Value::Null).await;
    assert_eq!(text, "Black is checkmated.");

    let (client, _ticket) = setup.ask(after("e4 e5 Bc4 Nc6 Bxf7")).await;
    let (text, error) = client.call("get_threat", Value::Null).await;
    assert!(error && text.contains("Black is in check"), "{text}");
}

#[tokio::test]
async fn finished_games_need_no_engine() {
    let setup = Setup::new("normal").await;
    let (client, _ticket) = setup.ask(after("f3 e5 g4")).await;
    let (text, error) = client.analyze(&["Qh4"]).await;
    assert!(!error);
    assert_eq!(text, "After 2... Qh4#:\nWhite is checkmated.");
    let (client, _ticket) = setup.ask(after("f3 e5 g4 Qh4")).await;
    let (text, error) = client.call("get_analysis", Value::Null).await;
    assert_eq!((text.as_str(), error), ("White is checkmated.", false));
    assert!(!setup.engine_log().contains("\ngo "));
}

#[tokio::test]
async fn an_engine_failure_is_reported_to_the_llm() {
    let setup = Setup::new("crash-always").await;
    let (client, _ticket) = setup.ask(GamePosition::new()).await;
    let (text, error) = client.call("get_analysis", Value::Null).await;
    assert!(error && !text.is_empty(), "{text}");
}

#[tokio::test]
async fn simultaneous_questions_keep_their_own_position() {
    let setup = Setup::new("normal").await;
    let (white, _a) = setup.ask(GamePosition::new()).await;
    let (black, _b) = setup.ask(after("e4")).await;
    for _ in 0..5 {
        let ((w, _), (b, _)) = tokio::join!(
            white.call("get_position", Value::Null),
            black.call("get_position", Value::Null)
        );
        assert!(w.contains("White to move."), "{w}");
        assert!(b.contains("Black to move."), "{b}");
        let ((w, _), (b, _)) = tokio::join!(white.analyze(&["d4"]), black.analyze(&["d5"]));
        assert!(w.starts_with("After 1. d4:"), "{w}");
        assert!(b.starts_with("After 1... d5:"), "{b}");
    }
    setup.engine_log();
}

#[tokio::test]
async fn access_ends_with_the_question() {
    let setup = Setup::new("normal").await;
    let (client, ticket) = setup.ask(GamePosition::new()).await;
    let (other, _other_ticket) = setup.ask(GamePosition::new()).await;
    client.call("get_position", Value::Null).await;
    drop(ticket);
    let denied = client.try_call("get_position", Value::Null).await;
    assert!(denied.is_err());
    // The other question is not affected.
    other.call("get_position", Value::Null).await;
}

/// Status of a plain request, with one header changed or added.
async fn status(server: &ToolServer, token: Option<&str>, header: (&str, &str)) -> u16 {
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
    let mut request = reqwest::Client::new()
        .post(server.url())
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream")
        .header(header.0, header.1)
        .body(body);
    if let Some(token) = token {
        request = request.header("Authorization", format!("Bearer {token}"));
    }
    request.send().await.unwrap().status().as_u16()
}

#[tokio::test]
async fn refuses_requests_it_should_not_get() {
    let setup = Setup::new("normal").await;
    let ticket = setup.open(GamePosition::new());
    let token = ticket.token();
    let plain = ("X-Test", "1");

    assert_eq!(status(&setup.server, Some(token), plain).await, 200);
    assert_eq!(status(&setup.server, None, plain).await, 401);
    assert_eq!(status(&setup.server, Some(""), plain).await, 401);
    assert_eq!(status(&setup.server, Some(&token[1..]), plain).await, 401);

    // A web page must not get through, even if it knew the token.
    for origin in ["https://example.com", "http://localhost", "null"] {
        let got = status(&setup.server, Some(token), ("Origin", origin)).await;
        assert_eq!(got, 403, "{origin}");
    }
    let got = status(&setup.server, Some(token), ("Host", "example.com")).await;
    assert_eq!(got, 403);
}

#[tokio::test]
async fn tokens_differ_and_are_not_printed() {
    let setup = Setup::new("normal").await;
    let (a, b) = (setup.open(GamePosition::new()), setup.open(after("e4")));
    assert_eq!(a.token().len(), 64);
    assert_ne!(a.token(), b.token());
    assert!(!format!("{a:?} {:?}", setup.server).contains(a.token()));
}

#[tokio::test]
async fn shutdown_closes_the_port() {
    let setup = Setup::new("normal").await;
    let url = setup.server.url();
    let _ticket = setup.open(GamePosition::new());
    setup.server.shutdown().await;
    assert!(reqwest::Client::new().post(url).send().await.is_err());
}
