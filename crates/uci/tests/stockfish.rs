//! Checks against a real engine. Skipped unless `COACH_ENGINE` names one:
//!
//! `COACH_ENGINE=/opt/homebrew/bin/stockfish cargo test -p uci --test stockfish`

use std::time::Duration;

use chess_core::GamePosition;
use tokio::time::timeout;
use uci::{Analysis, Analyzer, EngineConfig, Query, Score};

async fn start() -> Option<Analyzer> {
    let Ok(path) = std::env::var("COACH_ENGINE") else {
        eprintln!("skipped: COACH_ENGINE is not set");
        return None;
    };
    Some(Analyzer::start(EngineConfig::new(path)).await.unwrap())
}

async fn analyse(analyzer: &Analyzer, fen: &str, lines: u32) -> std::sync::Arc<Analysis> {
    analyzer
        .query(Query {
            position: GamePosition::from_fen(fen).unwrap(),
            lines,
            time: Duration::from_millis(500),
            depth: None,
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn finds_mate_and_gets_the_sign_right_for_both_sides() {
    let Some(analyzer) = start().await else {
        return;
    };
    let white = analyse(&analyzer, "6k1/5ppp/8/8/8/8/8/R3K3 w - - 0 1", 1).await;
    assert_eq!(white.lines[0].score, Score::Mate(1));
    assert_eq!(white.lines[0].san, ["Ra8#"]);

    let black = analyse(&analyzer, "r3k3/8/8/8/8/8/5PPP/6K1 b - - 0 1", 1).await;
    assert_eq!(black.lines[0].score, Score::Mate(-1));
    assert_eq!(black.lines[0].san, ["Ra1#"]);
}

#[tokio::test]
async fn reports_several_lines_with_chances() {
    let Some(analyzer) = start().await else {
        return;
    };
    let analysis = analyse(&analyzer, &GamePosition::new().fen(), 3).await;
    assert_eq!(analysis.lines.len(), 3);
    assert!(analysis.depth > 5);
    for line in &analysis.lines {
        let wdl = line.wdl.expect("Stockfish reports WDL");
        assert_eq!(wdl.win + wdl.draw + wdl.loss, 1000);
    }
}

#[tokio::test]
async fn live_analysis_resumes_after_queries() {
    let Some(analyzer) = start().await else {
        return;
    };
    let id = analyzer.set_live(GamePosition::new(), 3);
    let mut updates = analyzer.live_updates();
    for _ in 0..3 {
        analyse(&analyzer, "4k3/8/8/8/8/8/4P3/4K3 w - - 0 1", 2).await;
    }
    let depth = updates.borrow().analysis.as_ref().map_or(0, |a| a.depth);
    let update = timeout(
        Duration::from_secs(20),
        updates.wait_for(|u| u.analysis.as_ref().is_some_and(|a| a.depth > depth)),
    )
    .await
    .unwrap()
    .unwrap()
    .clone();
    assert_eq!(update.id, id);
    analyzer.shutdown().await;
}
