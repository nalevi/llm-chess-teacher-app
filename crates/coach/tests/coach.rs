//! Whole questions, with the scripted engine and the scripted `claude`.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

use chess_core::GamePosition;
use coach::{BackendError, ClaudeCode, Coach, CoachEvent, Part, Problem};
use tokio::time::{sleep, timeout};
use uci::{Analyzer, EngineConfig};

fn temporary(name: &str) -> PathBuf {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("coach-{name}-{n}"));
    let _ = std::fs::remove_file(&path);
    path
}

async fn coach_with(backend: ClaudeCode) -> Coach {
    let mut config = EngineConfig::new(env!("CARGO_BIN_EXE_coach-fake-engine"));
    let log = temporary("engine");
    config.args = vec!["normal".to_owned(), log.display().to_string()];
    let analyzer = Analyzer::start(config).await.unwrap();
    let mut coach = Coach::new(Arc::new(backend), analyzer).await.unwrap();
    coach.analysis_time = Duration::from_millis(50);
    coach
}

fn fake() -> ClaudeCode {
    ClaudeCode::new(env!("CARGO_BIN_EXE_fake-claude"))
}

/// Everything up to the end or the first error.
async fn ask(backend: ClaudeCode, question: &str) -> (Vec<CoachEvent>, Option<BackendError>) {
    let coach = coach_with(backend).await;
    let mut answer = coach.ask(GamePosition::new(), &[], question).await.unwrap();
    let mut events = Vec::new();
    while let Some(event) = answer.next().await {
        match event {
            Ok(event) => events.push(event),
            Err(error) => {
                assert!(answer.next().await.is_none());
                return (events, Some(error));
            }
        }
    }
    (events, None)
}

/// Text as it is, playable lines in `<>`, others in `!!`.
fn text(events: &[CoachEvent]) -> String {
    let mut out = String::new();
    for event in events {
        match event {
            CoachEvent::Part(Part::Text(text)) => out.push_str(text),
            CoachEvent::Part(Part::Line(line)) => match &line.problem {
                None => out.push_str(&format!("<{}>", line.moves.join(" "))),
                Some(Problem::NotPlayable(m)) => out.push_str(&format!("!{m}!")),
                Some(other) => panic!("{other:?}"),
            },
            CoachEvent::ToolCall { .. } => {}
        }
    }
    out
}

#[tokio::test]
async fn answers_with_checked_lines() {
    let (events, error) = ask(fake(), "What should I play?").await;
    assert_eq!(error, None);
    assert_eq!(text(&events), "Play <e4 e5> and not !Ke2!.\n\nGood luck!");
    let CoachEvent::ToolCall { name, input } = &events[0] else {
        panic!("{events:?}");
    };
    assert_eq!(name, "analyze_moves");
    assert_eq!(input["lines"][0], "e4");
}

#[tokio::test]
async fn works_without_partial_messages() {
    let (events, error) = ask(fake(), "MODE:whole").await;
    assert_eq!(error, None);
    assert_eq!(text(&events), "All at once: <e4>.");
}

#[tokio::test]
async fn stops_before_asking_if_the_setup_is_wrong() {
    for (mode, expected) in [
        (
            "api-key",
            BackendError::ApiKeyInUse("ANTHROPIC_API_KEY".into()),
        ),
        ("bad-token", BackendError::ToolsUnavailable),
        (
            "extra-tool",
            BackendError::UnexpectedTools(vec!["Bash".into()]),
        ),
    ] {
        let (events, error) = ask(fake(), &format!("MODE:{mode}")).await;
        assert_eq!((events, error), (vec![], Some(expected)), "{mode}");
    }
}

#[tokio::test]
async fn explains_failures() {
    let (_, error) = ask(fake(), "MODE:signed-out").await;
    assert_eq!(error, Some(BackendError::NotSignedIn));
    let (_, error) = ask(fake(), "MODE:limit").await;
    let Some(BackendError::LimitReached { resets_in: Some(_) }) = error else {
        panic!("{error:?}");
    };
    let (_, error) = ask(fake(), "MODE:no-model").await;
    assert!(error.unwrap().to_string().contains("selected model"));

    // What arrived before the crash is not lost.
    let (events, error) = ask(fake(), "MODE:crash").await;
    assert_eq!(text(&events), "Play <e4 e5> and not !Ke2!.\n\nThen [[e4");
    assert_eq!(error, Some(BackendError::Failed("something broke".into())));

    let (_, error) = ask(ClaudeCode::new("no-such-program"), "Hello?").await;
    let error = error.unwrap();
    assert!(matches!(error, BackendError::Start { .. }));
    assert!(error.to_string().contains("no-such-program"));
}

#[cfg(unix)]
#[tokio::test]
async fn reports_an_error_even_if_claude_keeps_running() {
    let (_, error) = ask(fake(), "MODE:mute").await;
    assert_eq!(error, Some(BackendError::Failed("something broke".into())));
}

/// The scripted program writes to `file` for as long as it runs.
async fn assert_ended(file: &Path) {
    let size = || std::fs::metadata(file).map_or(0, |m| m.len());
    for _ in 0..50 {
        let before = size();
        sleep(Duration::from_millis(200)).await;
        if size() == before {
            assert!(before > 0, "it never ran");
            return;
        }
    }
    panic!("claude is still running");
}

#[tokio::test]
async fn gives_up_after_the_timeout() {
    let file = temporary("timeout");
    let mut backend = fake();
    backend.timeout = Duration::from_secs(3);
    let (events, error) = ask(backend, &format!("MODE:hang:{}", file.display())).await;
    assert!(text(&events).starts_with("Play <e4 e5>"));
    assert_eq!(error, Some(BackendError::Timeout(Duration::from_secs(3))));
    assert_ended(&file).await;
}

#[tokio::test]
async fn dropping_the_answer_stops_claude() {
    let file = temporary("cancel");
    let coach = coach_with(fake()).await;
    let question = format!("MODE:hang:{}", file.display());
    let mut answer = coach
        .ask(GamePosition::new(), &[], &question)
        .await
        .unwrap();
    let first = timeout(Duration::from_secs(20), answer.next()).await;
    assert!(first.unwrap().unwrap().is_ok());
    while !file.exists() {
        sleep(Duration::from_millis(20)).await;
    }
    drop(answer);
    assert_ended(&file).await;
}

#[tokio::test]
async fn finished_games_can_be_discussed() {
    let coach = coach_with(fake()).await;
    let mut position = GamePosition::new();
    position.play_all("f3 e5 g4 Qh4").unwrap();
    // The scripted program expects a normal analysis and says what is missing.
    let mut answer = coach.ask(position, &[], "What happened?").await.unwrap();
    let Some(Err(BackendError::Failed(reason))) = answer.next().await else {
        panic!();
    };
    assert_eq!(reason, "fake-claude: no \"Best lines:\" in the prompt");
}
