//! A session with the scripted engine. That engine gives the first legal move in
//! alphabetical order +0.50 for the side to move, and stops on any mistake in the
//! protocol.

use std::{path::PathBuf, time::Duration};

use chess_core::GamePosition;
use session::{EngineView, GameResult, Place, PlayError, Session, Step, View};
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
        let at = session.views().borrow().game.at;
        session.play(at, &[m]).unwrap();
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
    session.set_engine(Ok(engine("normal", "follows"))).await;
    let view = wait(&mut views, |v| v.analysis.is_some()).await;
    assert!(matches!(view.engine, EngineView::Ready { .. }));
    let lines = view.analysis.unwrap().lines;
    assert_eq!(lines.len(), 3);
    assert!(lines[0].moves[0].text.starts_with("1. "));
    assert!(lines[0].score.starts_with('+'));
    assert!(view.white_share.unwrap() > 0.5);

    play(&session, "e2e4");
    let first = GamePosition::new();
    for _ in 0..20 {
        let view = wait(&mut views, |v| v.analysis.is_some()).await;
        // Never the old lines with the new board.
        assert_ne!(view.game.fen, first.fen());
        assert!(
            view.analysis.unwrap().lines[0].moves[0]
                .text
                .starts_with("1... ")
        );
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

#[tokio::test]
async fn shows_the_board_without_an_engine() {
    let session = Session::new();
    play(&session, "e2e4 f7f5");
    session.set_engine(Err("not found".to_owned())).await;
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
    let start = session.views().borrow().game.at;
    assert!(matches!(
        session.play(start, &["e2e5"]),
        Err(PlayError::Move(_))
    ));
    session.play(start, &["e2e4"]).unwrap();
    let view = session.views().borrow().clone();
    // A second drag on the old board.
    assert_eq!(session.play(start, &["d2d4"]), Err(PlayError::Outdated));
    assert_eq!(*session.views().borrow(), view);
}

#[tokio::test]
async fn a_finished_game_needs_no_engine() {
    let session = Session::new();
    let mut views = session.views();
    session.set_engine(Ok(engine("normal", "finished"))).await;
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
        .set_engine(Ok(EngineConfig::new("no-such-engine")))
        .await;
    let view = session.views().borrow().clone();
    assert!(matches!(view.engine, EngineView::Failed { .. }));

    let session = Session::new();
    let mut views = session.views();
    session
        .set_engine(Ok(engine("crash-always", "crash")))
        .await;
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
            async move { session.set_engine(Ok(config)).await }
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
    session.set_engine(Ok(engine("normal", "dropped"))).await;
    wait(&mut views, |v| v.analysis.is_some()).await;
    drop(session);
    timeout(Duration::from_secs(5), async {
        while views.changed().await.is_ok() {}
    })
    .await
    .expect("the session still runs");
}

fn place(session: &Session) -> Place {
    session.views().borrow().game.at
}

#[test]
fn walks_through_the_game() {
    let session = Session::new();
    let start = place(&session);
    play(&session, "e4 e5 Nf3");
    let end = place(&session);
    session.step(Step::Back);
    play(&session, "Nc3");
    let variation = place(&session);

    session.step(Step::Start);
    assert_eq!(place(&session), start);
    session.step(Step::Back);
    assert_eq!(place(&session), start);
    session.step(Step::End);
    assert_eq!(place(&session), variation);
    session.go_to(end).unwrap();
    session.step(Step::Forward);
    assert_eq!(place(&session), end);

    let tree = session.views().borrow().game.tree.clone();
    let sans: Vec<&str> = tree.iter().map(|m| m.san.as_str()).collect();
    assert_eq!(sans, ["e4", "e5", "Nf3", "Nc3"]);
}

#[test]
fn plays_a_whole_line_or_nothing() {
    let session = Session::new();
    let start = place(&session);
    let before = session.views().borrow().clone();
    assert!(matches!(
        session.play(start, &["e2e4", "e7e5", "e4e5"]),
        Err(PlayError::Move(_))
    ));
    assert_eq!(*session.views().borrow(), before);
    session.play(start, &["e2e4", "e7e5", "g1f3"]).unwrap();
    assert_eq!(session.views().borrow().game.tree.len(), 3);
}

#[test]
fn a_new_game_replaces_the_old_one() {
    let session = Session::new();
    play(&session, "e4");
    let old = place(&session);
    let before = session.views().borrow().clone();
    assert!(session.new_game("not a position").is_err());
    assert_eq!(*session.views().borrow(), before);

    let fen = "6k1/5ppp/8/8/8/8/8/R3K3 w - - 0 1";
    session.new_game(&format!(" {fen}\n")).unwrap();
    assert_eq!(session.views().borrow().game.fen, fen);
    assert!(session.views().borrow().game.tree.is_empty());

    // The same node exists in the new game, but it is another position.
    session.new_game("").unwrap();
    play(&session, "d4");
    assert_eq!(place(&session).node, old.node);
    assert_eq!(session.go_to(old), Err(PlayError::Outdated));
    assert_eq!(session.play(old, &["e5"]), Err(PlayError::Outdated));
}

#[tokio::test]
async fn the_number_of_lines_can_be_changed() {
    let session = Session::new();
    let mut views = session.views();
    session.set_engine(Ok(engine("normal", "lines"))).await;
    for count in [1, 5] {
        session.set_line_count(count);
        let view = wait(&mut views, |v| v.analysis.is_some()).await;
        assert_eq!(view.line_count, count);
        assert_eq!(view.analysis.unwrap().lines.len(), count as usize);
    }
    session.set_line_count(0);
    assert_eq!(session.views().borrow().line_count, 1);
    session.shutdown().await;
}

#[tokio::test]
async fn the_engine_can_be_replaced() {
    let session = Session::new();
    let mut views = session.views();
    session
        .set_engine(Ok(engine("crash-always", "broken")))
        .await;
    wait(&mut views, |v| {
        matches!(v.engine, EngineView::Failed { .. })
    })
    .await;

    // An engine that hangs does not get in the way of the next one.
    let hanging = tokio::spawn({
        let session = session.clone();
        let config = engine("silent", "hanging");
        async move { session.set_engine(Ok(config)).await }
    });
    wait(&mut views, |v| v.engine == EngineView::Starting).await;
    let working = session.set_engine(Ok(engine("normal", "working")));
    timeout(Duration::from_secs(5), working).await.unwrap();
    timeout(Duration::from_secs(5), hanging)
        .await
        .unwrap()
        .unwrap();
    let view = wait(&mut views, |v| v.analysis.is_some()).await;
    assert!(matches!(view.engine, EngineView::Ready { .. }));

    session.set_engine(Err("none".to_owned())).await;
    let view = views.borrow().clone();
    assert!(matches!(view.engine, EngineView::Failed { .. }));
    assert_eq!(view.analysis, None);
    session.shutdown().await;
}
