//! The conversation with the coach, with the scripted engine and the scripted
//! `claude`. The question chooses what that one does.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use coach::{ClaudeCode, Level};
use session::{AskError, ChatView, EntryState, PartView, Place, PlayError, Session};
use tokio::{
    sync::watch,
    time::{sleep, timeout},
};
use uci::EngineConfig;

fn temporary(name: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("chat-{name}"));
    let _ = std::fs::remove_file(&path);
    path
}

fn engine(test: &str) -> EngineConfig {
    let mut config = EngineConfig::new(env!("CARGO_BIN_EXE_session-fake-engine"));
    let log = temporary(&format!("{test}-engine"));
    config.args = vec!["normal".to_owned(), log.display().to_string()];
    config
}

async fn session(test: &str) -> Session {
    let session = Session::new();
    session.set_engine(Ok(engine(test))).await;
    let claude = ClaudeCode::new(env!("CARGO_BIN_EXE_session-fake-claude"));
    session.set_coach(Ok(Arc::new(claude)), Level::Club);
    session
}

fn place(session: &Session) -> Place {
    session.views().borrow().game.at
}

async fn wait(chats: &mut watch::Receiver<ChatView>, what: impl FnMut(&ChatView) -> bool) {
    timeout(Duration::from_secs(20), chats.wait_for(what))
        .await
        .expect("took too long")
        .unwrap();
}

/// Asks and waits for the end of the answer.
async fn ask(session: &Session, question: &str) -> ChatView {
    session.ask(place(session), question).unwrap();
    let mut chats = session.chats();
    wait(&mut chats, |c| {
        c.entries.last().unwrap().state != EntryState::Answering
    })
    .await;
    chats.borrow().clone()
}

fn text(text: &str) -> PartView {
    PartView::Text {
        text: text.to_owned(),
    }
}

#[tokio::test]
async fn answers_with_lines_that_can_be_played() {
    let session = session("answers").await;
    let asked_at = place(&session);
    let chat = ask(&session, " What should I play?\n").await;
    let entry = &chat.entries[0];
    assert_eq!(entry.question, "What should I play?");
    assert_eq!((entry.at, &entry.after), (asked_at, &None));
    assert_eq!(entry.state, EntryState::Done);
    assert_eq!(entry.lookups[0].tool, "analyze_moves");
    assert_eq!(entry.lookups[0].lines, ["e4"]);

    let [before, PartView::Line { moves }, between, wrong, after] = &entry.answer[..] else {
        panic!("{:?}", entry.answer);
    };
    assert_eq!((before, between), (&text("Play "), &text(" and not ")));
    assert_eq!(after, &text(".\n\nGood luck!"));
    let PartView::WrongLine { problem, .. } = wrong else {
        panic!("{wrong:?}");
    };
    assert_eq!(problem, "Ke2 cannot be played");
    let texts: Vec<&str> = moves.iter().map(|m| m.text.as_str()).collect();
    assert_eq!(texts, ["1. e4", "e5"]);

    // The line still works after the player has moved on.
    session.play(asked_at, &["d4"]).unwrap();
    let uci: Vec<&str> = moves.iter().map(|m| m.uci.as_str()).collect();
    session.play_from(asked_at, &uci).unwrap();
    let view = session.views().borrow().clone();
    let sans: Vec<&str> = view.game.tree.iter().map(|m| m.san.as_str()).collect();
    assert_eq!(sans, ["d4", "e4", "e5"]);

    let chat = ask(&session, "And here? MODE:whole").await;
    assert_eq!(chat.entries[1].after.as_deref(), Some("1... e5"));
    session.shutdown().await;
}

#[tokio::test]
async fn earlier_answers_are_sent_along() {
    let session = session("earlier").await;
    for expected in [0, 1, 2, 3, 3] {
        let chat = ask(&session, "MODE:earlier").await;
        let entry = chat.entries.last().unwrap();
        assert_eq!(entry.state, EntryState::Done);
        let answer = format!("Earlier questions: {expected}.");
        assert_eq!(entry.answer, [text(&answer)]);
        if expected == 0 {
            // Failed ones do not count.
            let chat = ask(&session, "MODE:signed-out").await;
            let EntryState::Failed { message } = &chat.entries[1].state else {
                panic!();
            };
            assert!(message.contains("not signed in"));
        }
    }
    session.shutdown().await;
}

/// The scripted program writes to `file` for as long as it runs.
async fn start_endless_answer(session: &Session, file: &Path) {
    let question = format!("MODE:hang:{}", file.display());
    session.ask(place(session), &question).unwrap();
    timeout(Duration::from_secs(20), async {
        while !file.exists() {
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
}

async fn assert_ended(file: &Path) {
    let size = || std::fs::metadata(file).unwrap().len();
    for _ in 0..30 {
        let before = size();
        sleep(Duration::from_millis(200)).await;
        if size() == before {
            return;
        }
    }
    panic!("claude is still running");
}

#[tokio::test]
async fn an_answer_can_be_stopped() {
    let session = session("stop").await;
    let file = temporary("stop");
    start_endless_answer(&session, &file).await;
    assert_eq!(session.ask(place(&session), "Hello?"), Err(AskError::Busy));
    let mut chats = session.chats();
    wait(&mut chats, |c| c.entries[0].answer.len() == 5).await;

    session.stop_answer();
    let chat = session.chats().borrow().clone();
    assert_eq!(chat.entries[0].state, EntryState::Stopped);
    assert_eq!(chat.entries[0].answer.len(), 5);
    assert_ended(&file).await;

    // The next question does not wait, and nothing late gets in.
    ask(&session, "MODE:whole").await;
    assert_eq!(session.chats().borrow().entries[0], chat.entries[0]);
    session.shutdown().await;
}

#[tokio::test]
async fn a_new_game_ends_the_conversation() {
    let session = session("new-game").await;
    let old = place(&session);
    let file = temporary("new-game");
    start_endless_answer(&session, &file).await;
    session.new_game("").unwrap();
    assert!(session.chats().borrow().entries.is_empty());
    assert_ended(&file).await;
    assert!(session.chats().borrow().entries.is_empty());
    assert_eq!(session.play_from(old, &["e4"]), Err(PlayError::Outdated));
    session.shutdown().await;
}

#[tokio::test]
async fn a_new_engine_ends_the_answer() {
    let session = session("new-engine").await;
    let file = temporary("new-engine");
    start_endless_answer(&session, &file).await;
    session.set_engine(Ok(engine("new-engine-2"))).await;
    let state = session.chats().borrow().entries[0].state.clone();
    let EntryState::Failed { message } = state else {
        panic!("{state:?}");
    };
    assert!(message.contains("engine was replaced"));
    assert_ended(&file).await;
    let chat = ask(&session, "MODE:whole").await;
    assert_eq!(chat.entries[1].state, EntryState::Done);
    session.shutdown().await;
}

#[tokio::test]
async fn shutdown_waits_for_answers_stopped_before() {
    let session = session("stop-and-quit").await;
    let file = temporary("stop-and-quit");
    start_endless_answer(&session, &file).await;
    session.stop_answer();
    session.shutdown().await;
    let size = std::fs::metadata(&file).unwrap().len();
    sleep(Duration::from_millis(300)).await;
    assert_eq!(std::fs::metadata(&file).unwrap().len(), size);
    let error = session.ask(place(&session), "Why?").unwrap_err();
    assert_eq!(error, AskError::NoCoach("the session has ended".into()));
}

#[tokio::test]
async fn shutdown_and_dropping_stop_the_answer() {
    let session = session("shutdown").await;
    let file = temporary("shutdown");
    start_endless_answer(&session, &file).await;
    timeout(Duration::from_secs(5), session.shutdown())
        .await
        .unwrap();
    assert_ended(&file).await;

    let session = self::session("dropped").await;
    let file = temporary("dropped");
    start_endless_answer(&session, &file).await;
    drop(session);
    assert_ended(&file).await;
}

#[tokio::test]
async fn says_at_once_what_is_missing() {
    let session = Session::new();
    let at = place(&session);
    assert_eq!(session.ask(at, " \n"), Err(AskError::Empty));
    assert_eq!(session.ask(at, &"é".repeat(2001)), Err(AskError::TooLong));
    session.set_coach(Err("not installed".to_owned()), Level::Club);
    let error = session.ask(at, "Why?").unwrap_err();
    assert_eq!(error.to_string(), "not installed");
    let claude = ClaudeCode::new("no-such-program");
    session.set_coach(Ok(Arc::new(claude)), Level::Club);
    assert_eq!(session.ask(at, "Why?"), Err(AskError::NoEngine));
    session.play(at, &["e4"]).unwrap();
    assert_eq!(session.ask(at, "Why?"), Err(AskError::Outdated));
    assert!(session.chats().borrow().entries.is_empty());
}
