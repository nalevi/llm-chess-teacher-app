//! The desktop app: connects the window in `ui` with a [`Session`].

// No console window next to the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;

use chess_core::NodeId;
use session::{Session, View};
use tauri::{
    AppHandle, Emitter, Manager, RunEvent, State,
    async_runtime::{block_on, spawn},
};
use uci::{EngineConfig, find_program};

/// Sent to the window with a complete [`View`] after every change.
const VIEW_EVENT: &str = "view";

fn main() {
    let app = tauri::Builder::default()
        .manage(Session::new())
        .invoke_handler(tauri::generate_handler![view, play])
        .setup(|app| {
            let session = app.state::<Session>().inner().clone();
            spawn(send_views(app.handle().clone(), session.clone()));
            spawn(start_engine(session));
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
fn play(session: State<'_, Session>, at: NodeId, uci: &str) -> Result<(), String> {
    session.play(at, uci).map_err(|e| e.to_string())
}

async fn send_views(app: AppHandle, session: Session) {
    let mut views = session.views();
    while views.changed().await.is_ok() {
        let view = views.borrow_and_update().clone();
        // Fails only while the window closes.
        let _ = app.emit(VIEW_EVENT, view);
    }
}

async fn start_engine(session: Session) {
    let engine = std::env::var_os("COACH_ENGINE")
        .map(PathBuf::from)
        .or_else(|| find_program("stockfish"));
    match engine {
        Some(path) => session.start_engine(EngineConfig::new(path)).await,
        None => session.engine_unavailable(
            "Stockfish was not found. Install it and start the app again.".to_owned(),
        ),
    }
}
