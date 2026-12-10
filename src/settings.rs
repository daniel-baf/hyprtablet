//! The user's saved ExpressKey shortcuts, in `$XDG_CONFIG_HOME/hyprtablet/settings.json`.

use crate::opentabletdriver::{normalize_shortcuts, OtdError, Shortcuts};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const DRAWING_SHORTCUTS: [&str; 4] = ["Control+Z", "Control+Shift+Z", "B", "E"];
pub const DESKTOP_SHORTCUTS: [&str; 4] = ["Super+1", "Super+2", "Super+3", "Super+4"];
pub const CLEAR_SHORTCUTS: [&str; 4] = ["", "", "", ""];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppSettings {
    pub expresskeys: Shortcuts,
}

impl Default for AppSettings {
    fn default() -> Self {
        AppSettings {
            expresskeys: DRAWING_SHORTCUTS.map(String::from),
        }
    }
}

/// `$XDG_CONFIG_HOME/hyprtablet/settings.json`, falling back to `~/.config`.
pub fn settings_path() -> PathBuf {
    let config_home = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config")
        });
    config_home.join("hyprtablet").join("settings.json")
}

/// The saved settings; defaults when the file is missing, unreadable or invalid.
pub fn load_settings(path: &Path) -> AppSettings {
    let parsed = std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|payload| {
            let keys: Vec<String> = payload
                .get("expresskeys")?
                .as_array()?
                .iter()
                .map(|v| v.as_str().map(str::to_string))
                .collect::<Option<_>>()?;
            normalize_shortcuts(&keys).ok()
        });
    parsed
        .map(|expresskeys| AppSettings { expresskeys })
        .unwrap_or_default()
}

/// Writes the settings atomically: a temporary file in the same directory, then a rename.
pub fn save_settings(settings: &AppSettings, path: &Path) -> Result<(), OtdError> {
    let shortcuts = normalize_shortcuts(&settings.expresskeys)?;
    let failed = || OtdError("Could not save Hyprtablet settings.".into());
    let dir = path.parent().ok_or_else(failed)?;
    std::fs::create_dir_all(dir).map_err(|_| failed())?;
    let name = path.file_name().ok_or_else(failed)?.to_string_lossy();
    let temporary = dir.join(format!(".{name}.{}", std::process::id()));
    let text = serde_json::to_string_pretty(&json!({ "expresskeys": shortcuts }))
        .expect("JSON values serialize")
        + "\n";
    let written = std::fs::write(&temporary, text).and_then(|_| std::fs::rename(&temporary, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
        return Err(failed());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh directory under the system temp dir, removed when dropped.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "hyprtablet-settings-test-{name}-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn settings_round_trip() {
        let scratch = Scratch::new("round-trip");
        let path = scratch.0.join("config").join("settings.json");
        let settings = AppSettings {
            expresskeys: ["Control+Z", "Control+Shift+Z", "", "E"].map(String::from),
        };

        save_settings(&settings, &path).unwrap();

        assert_eq!(load_settings(&path), settings);
        let leftovers: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(leftovers, ["settings.json"]);
    }

    #[test]
    fn save_settings_normalizes_and_rejects_invalid_shortcuts() {
        let scratch = Scratch::new("normalize");
        let path = scratch.0.join("settings.json");
        let settings = AppSettings {
            expresskeys: ["ctrl+z", "", "", ""].map(String::from),
        };
        save_settings(&settings, &path).unwrap();
        assert_eq!(load_settings(&path).expresskeys[0], "Control+Z");

        let bad = AppSettings {
            expresskeys: ["C;D", "", "", ""].map(String::from),
        };
        assert_eq!(
            save_settings(&bad, &path).unwrap_err().0,
            "Invalid shortcut: C;D"
        );
        assert_eq!(load_settings(&path).expresskeys[0], "Control+Z");
    }

    #[test]
    fn load_settings_uses_defaults_when_file_is_missing() {
        let scratch = Scratch::new("missing");
        assert_eq!(
            load_settings(&scratch.0.join("missing.json")).expresskeys,
            DRAWING_SHORTCUTS.map(String::from)
        );
    }

    #[test]
    fn load_settings_uses_defaults_for_invalid_json() {
        let scratch = Scratch::new("invalid-json");
        let path = scratch.0.join("settings.json");
        std::fs::write(&path, "not json").unwrap();
        assert_eq!(load_settings(&path), AppSettings::default());
    }

    #[test]
    fn load_settings_uses_defaults_for_invalid_shortcuts() {
        let scratch = Scratch::new("invalid-shortcuts");
        let path = scratch.0.join("settings.json");
        std::fs::write(&path, r#"{"expresskeys": ["only one"]}"#).unwrap();
        assert_eq!(load_settings(&path), AppSettings::default());
    }
}
