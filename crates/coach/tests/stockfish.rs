//! Checks the tools against a real engine. Set `COACH_ENGINE` to its path;
//! without it, these tests do nothing.

mod common;

use coach::{Question, ToolServer};
use common::{Client, after};
use serde_json::Value;
use uci::{Analyzer, EngineConfig};

#[tokio::test]
async fn answers_a_real_question() {
    let Some(engine) = std::env::var_os("COACH_ENGINE") else {
        eprintln!("COACH_ENGINE is not set, skipping");
        return;
    };
    let analyzer = Analyzer::start(EngineConfig::new(engine)).await.unwrap();
    let server = ToolServer::start().await.unwrap();
    // Why not simply take on e5? Because of Qd4, hitting the knight and e4.
    let position = after("1. e4 e5 2. Nf3 Nc6 3. Bb5 a6 4. Bxc6 dxc6");
    let ticket = server
        .open(Question::new(position, analyzer.clone()))
        .unwrap();
    let client = Client::connect(&server, ticket.token()).await;

    assert_eq!(client.tool_names().await.len(), 5);

    let (text, error) = client.analyze(&["Nxe5"]).await;
    println!("{text}\n");
    assert!(!error && text.contains("5... Qd4"), "{text}");
    assert!(text.contains("worse for White"), "{text}");

    let (text, error) = client.call("get_analysis", Value::Null).await;
    println!("{text}");
    assert!(!error && text.contains("White wins"), "{text}");

    let (text, error) = client.call("get_threat", Value::Null).await;
    println!("{text}");
    assert!(!error && text.starts_with("If White passed"), "{text}");
    analyzer.shutdown().await;
}
