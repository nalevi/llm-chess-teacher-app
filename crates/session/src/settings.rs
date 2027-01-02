use std::{
    fs, io,
    path::PathBuf,
    sync::{Mutex, PoisonError},
};

use coach::Level;
use serde::{Deserialize, Serialize};

/// The most alternative moves that can be shown.
pub const MAX_LINES: u32 = 5;

/// What the user can choose. Unknown or missing entries in a stored file do no
/// harm, so that other versions of the app can read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Path of the engine. `None` looks for Stockfish in the usual places.
    pub engine: Option<String>,
    /// Alternative moves shown for the current position.
    pub lines: u32,
    /// Path of Claude Code. `None` looks in the usual places.
    pub claude: Option<String>,
    /// How much chess the coach may assume.
    pub level: Level,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            engine: None,
            lines: 3,
            claude: None,
            level: Level::default(),
        }
    }
}

impl Settings {
    /// Brings values into their allowed range.
    fn tidy(mut self) -> Self {
        let tidy_path = |path: Option<String>| {
            path.map(|path| path.trim().to_owned())
                .filter(|path| !path.is_empty())
        };
        self.engine = tidy_path(self.engine);
        self.claude = tidy_path(self.claude);
        self.lines = self.lines.clamp(1, MAX_LINES);
        self
    }
}

/// The settings in use, and the file that remembers them.
#[derive(Debug)]
pub struct SettingsFile {
    path: PathBuf,
    current: Mutex<Settings>,
}

impl SettingsFile {
    /// Reads the file. Without a usable one, the defaults apply.
    pub fn open(path: PathBuf) -> Self {
        let stored = fs::read(&path)
            .ok()
            .and_then(|text| serde_json::from_slice::<Settings>(&text).ok())
            .unwrap_or_default();
        Self {
            path,
            current: Mutex::new(stored.tidy()),
        }
    }

    pub fn get(&self) -> Settings {
        self.current
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Uses these settings from now on and stores them. They also apply if
    /// storing them fails.
    pub fn set(&self, settings: Settings) -> io::Result<()> {
        let settings = settings.tidy();
        // Held until the file is written, so that the last change wins there too.
        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        current.clone_from(&settings);
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        // Never leaves half a file behind.
        let new = self.path.with_extension("new");
        fs::write(&new, serde_json::to_vec_pretty(&settings)?)?;
        fs::rename(&new, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_remembered() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new folder").join("settings.json");
        let file = SettingsFile::open(path.clone());
        assert_eq!(file.get(), Settings::default());

        file.set(Settings {
            engine: Some(" /opt/engine ".to_owned()),
            lines: 99,
            claude: Some(" ".to_owned()),
            level: Level::Beginner,
        })
        .unwrap();
        let wanted = Settings {
            engine: Some("/opt/engine".to_owned()),
            lines: MAX_LINES,
            claude: None,
            level: Level::Beginner,
        };
        assert_eq!(file.get(), wanted);
        assert_eq!(SettingsFile::open(path).get(), wanted);
    }

    #[test]
    fn a_damaged_or_foreign_file_does_no_harm() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, "{ not json").unwrap();
        assert_eq!(SettingsFile::open(path.clone()).get(), Settings::default());
        fs::write(&path, r#"{ "engine": "", "colour": "blue" }"#).unwrap();
        assert_eq!(SettingsFile::open(path).get(), Settings::default());
    }
}
