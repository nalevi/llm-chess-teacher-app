//! The desktop app: connects the window in `ui` with a [`Session`].

// No console window next to the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{path::PathBuf, sync::Arc, time::Duration};

use coach::{Backend, ClaudeCode};
use session::{ChatView, Place, Session, Settings, SettingsFile, Step, View};
use tauri::{
    AppHandle, Emitter, Manager, RunEvent, State,
    async_runtime::{block_on, spawn},
};
use tauri_plugin_dialog::DialogExt;
use uci::{EngineConfig, find_program};

/// Sent to the window with a complete [`View`] after every change.
const VIEW_EVENT: &str = "view";
/// Sent with a complete [`ChatView`] whenever the conversation changes.
const CHAT_EVENT: &str = "chat";
const CHAT_PAUSE: Duration = Duration::from_millis(50);

fn main() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Session::new())
        .invoke_handler(tauri::generate_handler![
            view,
            play,
            play_from,
            go_to,
            step,
            new_game,
            chat,
            ask,
            stop_answer,
            settings,
            change_settings,
            choose_engine,
            restart_engine,
        ])
        .setup(|app| {
            let path = app.path().app_config_dir()?.join("settings.json");
            let file = SettingsFile::open(path);
            let settings = file.get();
            app.manage(file);

            let session = app.state::<Session>().inner().clone();
            session.set_line_count(settings.lines);
            spawn(send_views(app.handle().clone(), session.clone()));
            spawn(send_chats(app.handle().clone(), session.clone()));
            use_coach(&session, &settings);
            use_engine(&session, settings);
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("the app could not be started");
    app.run(|app, event| {
        if let RunEvent::Exit = event {
            block_on(app.state::<Session>().shutdown());
        }
    });
}

/// What to show until the first event.
#[tauri::command]
fn view(session: State<'_, Session>) -> View {
    session.views().borrow().clone()
}

#[tauri::command]
fn play(session: State<'_, Session>, at: Place, moves: Vec<String>) -> Result<(), String> {
    session.play(at, &moves).map_err(|e| e.to_string())
}

/// For lines in the coach's answers, which start where the question was asked.
#[tauri::command]
fn play_from(session: State<'_, Session>, from: Place, moves: Vec<String>) -> Result<(), String> {
    session.play_from(from, &moves).map_err(|e| e.to_string())
}

#[tauri::command]
fn go_to(session: State<'_, Session>, to: Place) -> Result<(), String> {
    session.go_to(to).map_err(|e| e.to_string())
}

#[tauri::command]
fn step(session: State<'_, Session>, step: Step) {
    session.step(step);
}

#[tauri::command]
fn new_game(session: State<'_, Session>, fen: &str) -> Result<(), String> {
    session.new_game(fen).map_err(|e| e.to_string())
}

/// The conversation until the first event.
#[tauri::command]
fn chat(session: State<'_, Session>) -> ChatView {
    session.chats().borrow().clone()
}

/// Returns as soon as the question is accepted. Async, because the answer needs
/// the runtime.
#[tauri::command]
async fn ask(session: State<'_, Session>, at: Place, question: String) -> Result<(), String> {
    session.ask(at, &question).map_err(|e| e.to_string())
}

#[tauri::command]
fn stop_answer(session: State<'_, Session>) {
    session.stop_answer();
}

#[tauri::command]
fn settings(file: State<'_, SettingsFile>) -> Settings {
    file.get()
}

#[tauri::command]
fn change_settings(
    session: State<'_, Session>,
    file: State<'_, SettingsFile>,
    settings: Settings,
) -> Result<(), String> {
    let old = file.get();
    let stored = file.set(settings);
    let new = file.get();
    session.set_line_count(new.lines);
    use_coach(&session, &new);
    if new.engine != old.engine {
        use_engine(&session, new);
    }
    stored.map_err(|e| format!("The settings apply now but could not be saved: {e}"))
}

/// Lets the user pick a program. `None` if they changed their mind.
#[tauri::command]
async fn choose_engine(app: AppHandle) -> Result<Option<String>, String> {
    let Some(file) = app
        .dialog()
        .file()
        .set_title("Choose a chess engine")
        .blocking_pick_file()
    else {
        return Ok(None);
    };
    let path = file.into_path().map_err(|e| e.to_string())?;
    path.into_os_string()
        .into_string()
        .map(Some)
        .map_err(|_| "The name of this file cannot be used.".to_owned())
}

#[tauri::command]
fn restart_engine(session: State<'_, Session>, file: State<'_, SettingsFile>) {
    use_engine(&session, file.get());
}

async fn send_views(app: AppHandle, session: Session) {
    let mut views = session.views();
    while views.changed().await.is_ok() {
        let view = views.borrow_and_update().clone();
        // Fails only while the window closes.
        let _ = app.emit(VIEW_EVENT, view);
    }
}

async fn send_chats(app: AppHandle, session: Session) {
    let mut chats = session.chats();
    while chats.changed().await.is_ok() {
        let chat = chats.borrow_and_update().clone();
        let _ = app.emit(CHAT_EVENT, chat);
        // Text arrives in tiny pieces, and each event holds the whole chat.
        tokio::time::sleep(CHAT_PAUSE).await;
    }
}

/// Lets Claude Code answer, from the settings or else the installed one.
fn use_coach(session: &Session, settings: &Settings) {
    let coach = settings
        .claude
        .as_ref()
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("COACH_CLAUDE").map(PathBuf::from))
        .or_else(|| find_program("claude"))
        .map(|program| Arc::new(ClaudeCode::new(program)) as Arc<dyn Backend>)
        .ok_or_else(|| {
            "Claude Code was not found. Install it, or say where it is in the settings.".to_owned()
        });
    session.set_coach(coach, settings.level);
}

/// Starts the engine from the settings, or else one that is installed.
fn use_engine(session: &Session, settings: Settings) {
    let engine = settings
        .engine
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("COACH_ENGINE").map(PathBuf::from))
        .or_else(|| find_program("stockfish"))
        .map(EngineConfig::new)
        .ok_or_else(|| {
            "Stockfish was not found. Install it, or choose an engine in the settings.".to_owned()
        });
    let session = session.clone();
    spawn(async move { session.set_engine(engine).await });
}
