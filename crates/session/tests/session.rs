//! A session with the scripted engine. That engine gives the first legal move in
//! alphabetical order +0.50 for the side to move, and stops on any mistake in the
//! protocol.

use std::{path::PathBuf, time::Duration};

use chess_core::GamePosition;
use session::{EngineView, GameResult, PlayError, Session, View};
use tokio::{sync::watch, time::timeout};
use uci::EngineConfig;

fn engine(mode: &str, test: &str) -> EngineConfig {
    let log = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("session-{test}"));
    let _ = std::fs::remove_file(&log);
    let mut config = EngineConfig::new(env!("CARGO_BIN_EXE_session-fake-engine"));
    config.args = vec![mode.to_owned(), log.display().to_string()];
    config
}

fn play(session: &Session, moves: &str) {
    for m in moves.split(' ') {
        let node = session.views().borrow().game.node;
        session.play(node, m).unwrap();
    }
}

async fn wait(views: &mut watch::Receiver<View>, what: impl FnMut(&View) -> bool) -> View {
    timeout(Duration::from_secs(20), views.wait_for(what))
        .await
        .expect("took too long")
        .unwrap()
        .clone()
}

#[tokio::test]
async fn analysis_follows_the_board() {
    let session = Session::new();
    let mut views = session.views();
    session.start_engine(engine("normal", "follows")).await;
    let view = wait(&mut views, |v| v.analysis.is_some()).await;
    assert!(matches!(view.engine, EngineView::Ready { .. }));
    let lines = view.analysis.unwrap().lines;
    assert_eq!(lines.len(), 3);
    assert!(lines[0].moves.starts_with("1. "));
    assert!(lines[0].score.starts_with('+'));
    assert!(view.white_share.unwrap() > 0.5);

    play(&session, "e2e4");
    let first = GamePosition::new();
    for _ in 0..20 {
        let view = wait(&mut views, |v| v.analysis.is_some()).await;
        // Never the old lines with the new board.
        assert_ne!(view.game.fen, first.fen());
        assert!(view.analysis.unwrap().lines[0].moves.starts_with("1... "));
        assert!(view.white_share.unwrap() < 0.5);
        if timeout(Duration::from_millis(100), views.changed())
            .await
            .is_err()
        {
            break;
        }
    }
    session.shutdown().await;
}

#[test]
fn shows_the_board_without_an_engine() {
    let session = Session::new();
    play(&session, "e2e4 f7f5");
    session.engine_unavailable("not found".to_owned());
    let view = serde_json::to_value(&*session.views().borrow()).unwrap();
    assert_eq!(view["game"]["turn"], "white");
    assert_eq!(view["game"]["check"], false);
    assert_eq!(view["game"]["last_move"], serde_json::json!(["f7", "f5"]));
    assert_eq!(
        view["game"]["moves"][0],
        serde_json::json!({ "from": "b1", "to": "a3", "promotion": false })
    );
    assert_eq!(
        view["engine"],
        serde_json::json!({ "state": "failed", "message": "not found" })
    );
    assert_eq!(view["analysis"], serde_json::Value::Null);

    play(&session, "d1h5");
    assert!(session.views().borrow().game.check);
}

#[test]
fn refuses_wrong_and_outdated_moves() {
    let session = Session::new();
    let start = session.views().borrow().game.node;
    assert!(matches!(
        session.play(start, "e2e5"),
        Err(PlayError::Move(_))
    ));
    session.play(start, "e2e4").unwrap();
    let view = session.views().borrow().clone();
    // A second drag on the old board.
    assert_eq!(session.play(start, "d2d4"), Err(PlayError::Outdated));
    assert_eq!(*session.views().borrow(), view);
}

#[tokio::test]
async fn a_finished_game_needs_no_engine() {
    let session = Session::new();
    let mut views = session.views();
    session.start_engine(engine("normal", "finished")).await;
    wait(&mut views, |v| v.analysis.is_some()).await;
    play(&session, "f3 e5 g4 Qh4");
    // Late results of the position before must not appear.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let view = views.borrow().clone();
    assert_eq!(view.game.result, Some(GameResult::BlackWins));
    assert_eq!(view.white_share, Some(0.0));
    assert_eq!(view.analysis, None);
    assert!(view.game.moves.is_empty());
    assert!(matches!(view.engine, EngineView::Ready { .. }));
    session.shutdown().await;
}

#[tokio::test]
async fn engine_problems_are_shown() {
    let session = Session::new();
    session
        .start_engine(EngineConfig::new("no-such-engine"))
        .await;
    let view = session.views().borrow().clone();
    assert!(matches!(view.engine, EngineView::Failed { .. }));

    let session = Session::new();
    let mut views = session.views();
    session.start_engine(engine("crash-always", "crash")).await;
    wait(&mut views, |v| {
        matches!(v.engine, EngineView::Failed { .. })
    })
    .await;
    play(&session, "e2e4");
    session.shutdown().await;
}

#[tokio::test]
async fn shutdown_ends_an_engine_that_is_still_starting() {
    for mode in ["normal", "silent"] {
        let session = Session::new();
        let starting = tokio::spawn({
            let session = session.clone();
            let config = engine(mode, &format!("starting-{mode}"));
            async move { session.start_engine(config).await }
        });
        tokio::task::yield_now().await;
        timeout(Duration::from_secs(3), session.shutdown())
            .await
            .expect("shutdown waited for the handshake");
        timeout(Duration::from_secs(3), starting)
            .await
            .expect("the engine still starts")
            .unwrap();
        assert_eq!(session.views().borrow().engine, EngineView::Starting);
    }
}

#[tokio::test]
async fn a_dropped_session_ends_by_itself() {
    let session = Session::new();
    let mut views = session.views();
    session.start_engine(engine("normal", "dropped")).await;
    wait(&mut views, |v| v.analysis.is_some()).await;
    drop(session);
    timeout(Duration::from_secs(5), async {
        while views.changed().await.is_ok() {}
    })
    .await
    .expect("the session still runs");
}
