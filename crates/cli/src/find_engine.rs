//! Looks for an installed Stockfish, so that `--engine` is usually not needed.

use std::path::PathBuf;

const NAME: &str = if cfg!(windows) {
    "stockfish.exe"
} else {
    "stockfish"
};

/// Places that are often missing from `PATH`.
const USUAL_PLACES: &[&str] = &[
    "/opt/homebrew/bin",
    "/usr/local/bin",
    "/usr/games",
    "/usr/bin",
];

pub fn find_engine() -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .chain(USUAL_PLACES.iter().map(PathBuf::from))
        .map(|dir| dir.join(NAME))
        .find(|candidate| candidate.is_file())
}
