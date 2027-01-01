//! The desktop app: connects the window in `ui` with a [`Session`].

// No console window next to the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;

use session::{Place, Session, Settings, SettingsFile, Step, View};
use tauri::{
    AppHandle, Emitter, Manager, RunEvent, State,
    async_runtime::{block_on, spawn},
};
use tauri_plugin_dialog::DialogExt;
use uci::{EngineConfig, find_program};

/// Sent to the window with a complete [`View`] after every change.
const VIEW_EVENT: &str = "view";

fn main() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Session::new())
        .invoke_handler(tauri::generate_handler![
            view,
            play,
            go_to,
            step,
            new_game,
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
