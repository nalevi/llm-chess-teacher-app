//! Runs the analyzer against the scripted engine in `fake-engine`, which ends
//! itself and logs `VIOLATION` on any protocol mistake.

use std::{
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};

use chess_core::GamePosition;
use tokio::time::timeout;
use uci::{Analyzer, AnalyzerError, EngineConfig, EngineError, EngineStatus, Query, Score};

struct Setup {
    config: EngineConfig,
    log: PathBuf,
}

impl Setup {
    fn new(mode: &str) -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let log = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{mode}-{n}.log"));
        let _ = std::fs::remove_file(&log);
        let mut config = EngineConfig::new(env!("CARGO_BIN_EXE_fake-engine"));
        config.args = vec![mode.to_owned(), log.display().to_string()];
        Self { config, log }
    }

    async fn start(&self) -> Analyzer {
        Analyzer::start(self.config.clone()).await.unwrap()
    }

    fn log(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }

    fn searches(&self) -> usize {
        self.log().lines().filter(|l| l.starts_with("go ")).count()
    }

    fn assert_no_violation(&self) {
        let log = self.log();
        assert!(!log.contains("VIOLATION"), "{log}");
    }
}

fn after(moves: &str) -> GamePosition {
    let mut p = GamePosition::new();
    p.play_all(moves).unwrap();
    p
}

fn query(position: GamePosition, ms: u64) -> Query {
    Query {
        position,
        lines: 1,
        time: Duration::from_millis(ms),
        depth: None,
    }
}

/// Waits for a live result that satisfies `accept`.
async fn live_result(
    analyzer: &Analyzer,
    accept: impl Fn(&uci::LiveUpdate) -> bool,
) -> uci::LiveUpdate {
    let mut updates = analyzer.live_updates();
    timeout(Duration::from_secs(10), updates.wait_for(accept))
        .await
        .expect("no matching live update in time")
        .unwrap()
        .clone()
}

async fn wait_for_status(analyzer: &Analyzer, accept: impl Fn(&EngineStatus) -> bool) {
    timeout(Duration::from_secs(10), analyzer.status().wait_for(accept))
        .await
        .expect("status not reached in time")
        .unwrap();
}

#[tokio::test]
async fn query_returns_lines_from_whites_view() {
    let setup = Setup::new("normal");
    let analyzer = setup.start().await;
    assert_eq!(analyzer.engine_info().name, "Fake Engine");

    let mut q = query(after("e4"), 50);
    q.lines = 3;
    let analysis = analyzer.query(q).await.unwrap();

    assert_eq!(analysis.lines.len(), 3);
    // The engine says +0.50 for Black, who is to move.
    assert_eq!(analysis.lines[0].score, Score::Centipawns(-50));
    assert_eq!(analysis.fen, after("e4").fen());
    setup.assert_no_violation();
}

#[tokio::test]
async fn query_respects_depth_and_line_limits() {
    let setup = Setup::new("normal");
    let analyzer = setup.start().await;

    // More lines than there are legal moves.
    let position = GamePosition::from_fen("k7/8/8/8/8/8/8/K7 w - - 0 1").unwrap();
    let analysis = analyzer
        .query(Query {
            position,
            lines: 5,
            time: Duration::from_secs(5),
            depth: Some(4),
        })
        .await
        .unwrap();
    assert_eq!(analysis.depth, 4);
    assert_eq!(analysis.lines.len(), 3);
}

#[tokio::test]
async fn works_with_an_engine_without_options() {
    let setup = Setup::new("minimal");
    let analyzer = setup.start().await;
    let mut q = query(GamePosition::new(), 30);
    q.lines = 3;
    assert_eq!(analyzer.query(q).await.unwrap().lines.len(), 1);
    assert!(!setup.log().contains("setoption"));
}

#[tokio::test]
async fn option_values_are_kept_in_range() {
    let mut setup = Setup::new("normal");
    setup.config.threads = 64;
    setup.config.hash_mb = 4096;
    setup.start().await;
    assert!(setup.log().contains("setoption name Threads value 2\n"));
    assert!(setup.log().contains("setoption name Hash value 64\n"));
}

#[tokio::test]
async fn bad_options_are_refused() {
    for (name, value) in [("Nope", "1"), ("Hash", "1\nquit"), ("multipv", "3")] {
        let mut setup = Setup::new("normal");
        setup.config.options = vec![(name.into(), value.into())];
        let result = Analyzer::start(setup.config.clone()).await;
        assert!(
            matches!(
                result,
                Err(EngineError::UnknownOption(_) | EngineError::InvalidOption(_))
            ),
            "{name}"
        );
    }
}

#[tokio::test]
async fn query_interrupts_live_analysis_which_then_resumes() {
    let setup = Setup::new("normal");
    let analyzer = setup.start().await;

    let id = analyzer.set_live(GamePosition::new(), 2);
    let before = live_result(&analyzer, |u| u.id == id && u.analysis.is_some())
        .await
        .analysis
        .unwrap();

    let analysis = analyzer.query(query(after("d4"), 50)).await.unwrap();
    assert_eq!(analysis.fen, after("d4").fen());

    // Live results never step back to a lower depth when the search restarts.
    let now = analyzer.live_updates().borrow().analysis.clone().unwrap();
    assert!(now.depth >= before.depth);
    let depth = now.depth;
    let later = live_result(&analyzer, |u| {
        u.analysis.as_ref().is_some_and(|a| a.depth > depth)
    })
    .await;
    assert_eq!(later.id, id);
    assert_eq!(later.analysis.unwrap().fen, GamePosition::new().fen());
    setup.assert_no_violation();
}

#[tokio::test]
async fn late_output_never_reaches_the_new_position() {
    let setup = Setup::new("slow-stop");
    let analyzer = setup.start().await;
    let first = analyzer.set_live(GamePosition::new(), 1);
    live_result(&analyzer, |u| u.id == first && u.analysis.is_some()).await;

    let position = after("e4");
    let second = analyzer.set_live(position.clone(), 1);
    let mut updates = analyzer.live_updates();
    let until = Instant::now() + Duration::from_millis(500);
    let mut results = 0;
    while Instant::now() < until {
        let _ = timeout(Duration::from_millis(50), updates.changed()).await;
        let update = updates.borrow_and_update().clone();
        if update.id == second
            && let Some(analysis) = update.analysis
        {
            assert_eq!(analysis.fen, position.fen());
            results += 1;
        }
    }
    assert!(results > 0);
    setup.assert_no_violation();
}

#[tokio::test]
async fn rapid_position_changes_are_safe() {
    let setup = Setup::new("normal");
    let analyzer = setup.start().await;
    let mut position = GamePosition::new();
    let mut last = 0;
    for m in ["e4", "e5", "Nf3", "Nc6", "Bb5", "a6", "Ba4", "Nf6", "O-O"] {
        position.play(m).unwrap();
        last = analyzer.set_live(position.clone(), 3);
        tokio::time::sleep(Duration::from_millis(3)).await;
    }
    let update = live_result(&analyzer, |u| u.id == last && u.analysis.is_some()).await;
    assert_eq!(update.analysis.unwrap().fen, position.fen());
    setup.assert_no_violation();
}

#[tokio::test]
async fn live_updates_are_throttled() {
    let setup = Setup::new("normal");
    let analyzer = setup.start().await;
    let mut updates = analyzer.live_updates();
    analyzer.set_live(GamePosition::new(), 1);
    let until = Instant::now() + Duration::from_secs(1);
    let mut count = 0;
    while Instant::now() < until {
        if timeout(Duration::from_millis(200), updates.changed())
            .await
            .is_ok()
        {
            updates.borrow_and_update();
            count += 1;
        }
    }
    // The engine reports about 200 depths in this time.
    assert!((3..=13).contains(&count), "{count} updates");
}

#[tokio::test]
async fn repeated_queries_use_the_cache() {
    let setup = Setup::new("normal");
    let analyzer = setup.start().await;
    let first = analyzer.query(query(after("e4"), 40)).await.unwrap();
    let again = analyzer.query(query(after("e4"), 20)).await.unwrap();
    assert_eq!(first, again);
    assert_eq!(setup.searches(), 1);

    // Asking for more time needs a new search.
    analyzer.query(query(after("e4"), 60)).await.unwrap();
    assert_eq!(setup.searches(), 2);
}

#[tokio::test]
async fn dropping_a_query_cancels_it() {
    let setup = Setup::new("normal");
    let analyzer = setup.start().await;
    let long = analyzer.query(query(GamePosition::new(), 60_000));
    assert!(timeout(Duration::from_millis(100), long).await.is_err());

    let start = Instant::now();
    analyzer.query(query(after("e4"), 20)).await.unwrap();
    assert!(start.elapsed() < Duration::from_secs(2));
    setup.assert_no_violation();
}

#[tokio::test]
async fn finished_games_are_not_sent_to_the_engine() {
    let setup = Setup::new("normal");
    let analyzer = setup.start().await;
    let mate = after("f3 e5 g4 Qh4");
    assert_eq!(
        analyzer.query(query(mate.clone(), 20)).await,
        Err(AnalyzerError::GameOver)
    );
    analyzer.set_live(mate, 1);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(setup.searches(), 0);
}

#[tokio::test]
async fn live_analysis_survives_a_crash() {
    let setup = Setup::new("crash-once");
    let analyzer = setup.start().await;
    let id = analyzer.set_live(GamePosition::new(), 1);
    let update = live_result(&analyzer, |u| {
        u.analysis.as_ref().is_some_and(|a| a.depth > 10)
    })
    .await;
    assert_eq!(update.id, id);
    assert_eq!(*analyzer.status().borrow(), EngineStatus::Ready);
    assert_eq!(setup.searches(), 2);
}

#[tokio::test]
async fn crash_error_carries_the_engines_last_words() {
    let setup = Setup::new("crash-once");
    let analyzer = setup.start().await;
    let error = analyzer
        .query(query(GamePosition::new(), 5_000))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("CRITICAL ERROR"), "{error}");
    // The next query waits for the restart and works.
    analyzer.query(query(after("e4"), 20)).await.unwrap();
}

#[tokio::test]
async fn gives_up_after_repeated_crashes_until_restarted() {
    let setup = Setup::new("crash-always");
    let analyzer = setup.start().await;
    analyzer.set_live(GamePosition::new(), 1);
    wait_for_status(&analyzer, |s| matches!(s, EngineStatus::Failed(_))).await;
    assert_eq!(setup.searches(), 3);

    // Queries fail at once instead of hanging.
    let result = timeout(
        Duration::from_secs(1),
        analyzer.query(query(after("e4"), 20)),
    )
    .await
    .unwrap();
    assert!(matches!(result, Err(AnalyzerError::Engine(_))));

    analyzer.stop_live();
    analyzer.restart();
    wait_for_status(&analyzer, |s| *s == EngineStatus::Ready).await;
}

#[tokio::test]
async fn an_engine_that_ignores_stop_is_replaced() {
    let setup = Setup::new("ignore-stop");
    let analyzer = setup.start().await;
    analyzer.set_live(GamePosition::new(), 1);
    live_result(&analyzer, |u| u.analysis.is_some()).await;

    // Needs the live search to end, which takes killing the engine.
    analyzer.stop_live();
    let analysis = analyzer.query(query(after("e4"), 20)).await.unwrap();
    assert_eq!(analysis.fen, after("e4").fen());
}

#[tokio::test]
async fn explains_why_an_engine_cannot_be_used() {
    let missing = Analyzer::start(EngineConfig::new("/no/such/engine")).await;
    assert!(matches!(missing, Err(EngineError::Start { .. })));

    let setup = Setup::new("not-uci");
    let result = Analyzer::start(setup.config.clone()).await;
    assert!(matches!(result, Err(EngineError::NotUci(_))));
}

#[tokio::test]
async fn shutdown_ends_the_engine_even_during_a_search() {
    let setup = Setup::new("normal");
    let analyzer = setup.start().await;
    analyzer.set_live(GamePosition::new(), 1);
    live_result(&analyzer, |u| u.analysis.is_some()).await;
    let other = analyzer.clone();
    timeout(Duration::from_secs(2), analyzer.shutdown())
        .await
        .unwrap();
    assert!(setup.log().ends_with("quit\n"));
    assert_eq!(
        other.query(query(GamePosition::new(), 20)).await,
        Err(AnalyzerError::Closed)
    );
}

#[tokio::test]
async fn shutdown_does_not_wait_for_a_restarting_engine() {
    let setup = Setup::new("silent-restart");
    let analyzer = setup.start().await;
    analyzer.set_live(GamePosition::new(), 1);
    let restarting = async {
        while setup.log().matches("uci\n").count() < 2 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    timeout(Duration::from_secs(10), restarting).await.unwrap();
    timeout(Duration::from_secs(3), analyzer.shutdown())
        .await
        .expect("shutdown waited for the handshake");
}
