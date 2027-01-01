use std::path::PathBuf;

/// Places that are often missing from `PATH`, above all in desktop apps.
const USUAL_PLACES: &[&str] = &[
    "/opt/homebrew/bin",
    "/usr/local/bin",
    "/usr/games",
    "/usr/bin",
];

/// Looks for an installed program such as `stockfish`, so that users rarely have
/// to say where it is.
pub fn find_program(name: &str) -> Option<PathBuf> {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .chain(USUAL_PLACES.iter().map(PathBuf::from))
        // Where Claude Code's own installer puts it, on every system.
        .chain(std::env::home_dir().map(|home| home.join(".local").join("bin")))
        .map(|dir| dir.join(&file))
        .find(|candidate| candidate.is_file())
}
