//! Binds the four ExpressKeys through OpenTabletDriver's `otd` console. All calls go through
//! the [`Otd`] trait so tests use fakes.

use crate::process::{run_with_timeout, RunError};
use serde_json::{json, Value};
use std::ffi::OsStr;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const BUTTON_COUNT: usize = 4;
pub const OTD_TIMEOUT: Duration = Duration::from_secs(8);
pub const KEY_BINDING_PATH: &str = "OpenTabletDriver.Desktop.Binding.KeyBinding";
pub const MULTI_KEY_BINDING_PATH: &str = "OpenTabletDriver.Desktop.Binding.MultiKeyBinding";
const MAX_SHORTCUT_LEN: usize = 128;
const MAX_KEYS: usize = 6;
const OTD_EXECUTABLES: [&str; 2] = ["otd", "OpenTabletDriver.Console"];

/// One shortcut per ExpressKey; an empty string disables the button.
pub type Shortcuts = [String; BUTTON_COUNT];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtdError(pub String);

impl fmt::Display for OtdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for OtdError {}

fn err(msg: impl Into<String>) -> OtdError {
    OtdError(msg.into())
}

/// Abstraction over the `otd` executable.
pub trait Otd {
    fn run(&self, args: &[&str]) -> Result<String, OtdError>;
}

/// Real implementation that spawns `otd` (or `OpenTabletDriver.Console`).
pub struct SystemOtd;

/// The first OpenTabletDriver console found in `path` (a `PATH`-style list).
fn find_otd(path: Option<&OsStr>) -> Option<PathBuf> {
    let dirs: Vec<PathBuf> = std::env::split_paths(path?).collect();
    OTD_EXECUTABLES
        .iter()
        .find_map(|name| dirs.iter().map(|d| d.join(name)).find(|p| p.is_file()))
}

impl Otd for SystemOtd {
    fn run(&self, args: &[&str]) -> Result<String, OtdError> {
        run_otd(std::env::var_os("PATH").as_deref(), args)
    }
}

fn run_otd(path: Option<&OsStr>, args: &[&str]) -> Result<String, OtdError> {
    let exe = find_otd(path).ok_or_else(|| {
        err("OpenTabletDriver is not installed. Install the 'opentabletdriver' package first.")
    })?;
    let out = run_with_timeout(&exe.to_string_lossy(), args, OTD_TIMEOUT).map_err(|e| match e {
        RunError::NotFound => err("OpenTabletDriver is not installed."),
        RunError::TimedOut => err(format!(
            "OpenTabletDriver did not respond within {} seconds.",
            OTD_TIMEOUT.as_secs_f64()
        )),
        RunError::Io(e) => err(e),
    })?;
    if !out.success {
        return Err(err(out.failure_message("OpenTabletDriver command failed.")));
    }
    let stdout = out.stdout.trim();
    if stdout.contains("Daemon not running")
        || stdout.contains("Cannot get settings without a daemon")
    {
        return Err(err(
            "OpenTabletDriver is installed, but its daemon is not running.",
        ));
    }
    Ok(stdout.to_string())
}

fn is_key(key: &str) -> bool {
    let mut chars = key.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric())
}

/// `F1`..`F24`, in either case, without leading zeros.
fn is_function_key(key: &str) -> bool {
    key.strip_prefix(['f', 'F']).is_some_and(|n| {
        !n.starts_with('0') && n.parse::<u8>().is_ok_and(|n| (1..=24).contains(&n))
    })
}

fn alias(key: &str) -> Option<&'static str> {
    Some(match key.to_ascii_lowercase().as_str() {
        "ctrl" | "control" => "Control",
        "shift" => "Shift",
        "alt" => "Alt",
        "cmd" | "command" | "meta" | "super" | "win" => "Super",
        _ => return None,
    })
}

/// `ctrl+shift+z` -> `Control+Shift+Z`. Up to six keys joined by `+`, letters and digits only.
pub fn normalize_shortcut(shortcut: &str) -> Result<String, OtdError> {
    let shortcut = shortcut.trim();
    if shortcut.is_empty() {
        return Ok(String::new());
    }
    let keys: Vec<&str> = shortcut.split('+').collect();
    if shortcut.len() > MAX_SHORTCUT_LEN || keys.len() > MAX_KEYS || !keys.iter().all(|k| is_key(k))
    {
        return Err(err(format!("Invalid shortcut: {shortcut}")));
    }
    let normalized: Vec<String> = keys
        .iter()
        .map(|key| {
            if let Some(a) = alias(key) {
                a.to_string()
            } else if key.len() == 1 || is_function_key(key) {
                key.to_ascii_uppercase()
            } else {
                let (first, rest) = key.split_at(1);
                first.to_ascii_uppercase() + rest
            }
        })
        .collect();
    Ok(normalized.join("+"))
}

pub fn normalize_shortcuts<S: AsRef<str>>(shortcuts: &[S]) -> Result<Shortcuts, OtdError> {
    if shortcuts.len() != BUTTON_COUNT {
        return Err(err(format!(
            "Exactly {BUTTON_COUNT} ExpressKey shortcuts are required."
        )));
    }
    let mut out: Shortcuts = Default::default();
    for (slot, s) in out.iter_mut().zip(shortcuts) {
        *slot = normalize_shortcut(s.as_ref())?;
    }
    Ok(out)
}

/// Names of the tablets OpenTabletDriver has detected.
pub fn list_driver_tablets(otd: &dyn Otd) -> Result<Vec<String>, OtdError> {
    Ok(otd
        .run(&["gettablets"])?
        .lines()
        .map(|line| {
            line.split(" (Vendor/Product IDs:")
                .next()
                .unwrap_or("")
                .trim()
        })
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .collect())
}

/// The only tablet OpenTabletDriver has detected; zero or several is an error.
pub fn select_driver_tablet(otd: &dyn Otd) -> Result<String, OtdError> {
    let mut tablets = list_driver_tablets(otd)?;
    match tablets.len() {
        0 => Err(err(
            "No tablet is connected to OpenTabletDriver. Connect it by USB and press Detect Tablets in OpenTabletDriver.",
        )),
        1 => Ok(tablets.remove(0)),
        _ => Err(err(
            "More than one tablet is active in OpenTabletDriver. Disconnect the others before applying ExpressKeys.",
        )),
    }
}

fn find_profile<'a>(settings: &'a mut Value, tablet: &str) -> Result<&'a mut Value, OtdError> {
    let profiles = settings
        .get_mut("Profiles")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| err("OpenTabletDriver returned an invalid settings file."))?;
    let wanted = tablet.to_lowercase();
    profiles
        .iter_mut()
        .find(|p| {
            p.is_object()
                && p.get("Tablet")
                    .and_then(Value::as_str)
                    .is_some_and(|t| t.to_lowercase() == wanted)
        })
        .ok_or_else(|| err(format!("OpenTabletDriver has no profile for '{tablet}'.")))
}

fn aux_buttons<'a>(profile: &'a mut Value, tablet: &str) -> Result<&'a mut Vec<Value>, OtdError> {
    let bindings = profile
        .get_mut("Bindings")
        .filter(|b| b.is_object())
        .ok_or_else(|| {
            err(format!(
                "The profile for '{tablet}' has no bindings section."
            ))
        })?;
    bindings
        .get_mut("AuxButtons")
        .and_then(Value::as_array_mut)
        .filter(|a| a.len() >= BUTTON_COUNT)
        .ok_or_else(|| {
            err(format!(
                "The profile for '{tablet}' does not expose four ExpressKeys."
            ))
        })
}

fn make_binding(shortcut: &str) -> Value {
    if shortcut.is_empty() {
        Value::Null
    } else if shortcut.contains('+') {
        json!({
            "Path": MULTI_KEY_BINDING_PATH,
            "Settings": [{"Property": "Keys", "Value": shortcut}],
            "Enable": true,
        })
    } else {
        json!({
            "Path": KEY_BINDING_PATH,
            "Settings": [{"Property": "Key", "Value": shortcut}],
            "Enable": true,
        })
    }
}

fn binding_shortcut(binding: &Value) -> String {
    let property = match binding.get("Path").and_then(Value::as_str) {
        Some(KEY_BINDING_PATH) => "Key",
        Some(MULTI_KEY_BINDING_PATH) => "Keys",
        _ => return String::new(),
    };
    binding
        .get("Settings")
        .and_then(Value::as_array)
        .and_then(|items| {
            items
                .iter()
                .rev()
                .find(|item| item.get("Property").and_then(Value::as_str) == Some(property))
        })
        .and_then(|item| item.get("Value"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

/// A copy of `settings` with the first four AuxButtons of `tablet` bound to `shortcuts`.
/// Every other button, profile and setting is kept as it was.
pub fn update_settings<S: AsRef<str>>(
    settings: &Value,
    tablet: &str,
    shortcuts: &[S],
) -> Result<Value, OtdError> {
    let normalized = normalize_shortcuts(shortcuts)?;
    let mut updated = settings.clone();
    let profile = find_profile(&mut updated, tablet)?;
    let buttons = aux_buttons(profile, tablet)?;
    for (slot, shortcut) in buttons.iter_mut().zip(&normalized) {
        *slot = make_binding(shortcut);
    }
    Ok(updated)
}

/// The shortcuts bound to the first four AuxButtons of `tablet`; other bindings read as empty.
pub fn read_shortcuts(settings: &Value, tablet: &str) -> Result<Shortcuts, OtdError> {
    let mut settings = settings.clone();
    let profile = find_profile(&mut settings, tablet)?;
    let buttons = aux_buttons(profile, tablet)?;
    let mut out: Shortcuts = Default::default();
    for (slot, binding) in out.iter_mut().zip(buttons.iter()) {
        *slot = binding_shortcut(binding);
    }
    Ok(out)
}

/// A private temporary directory, removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Result<Self, OtdError> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!("hyprtablet-{}-{nanos}", std::process::id()));
        // create_dir fails if the path exists, so nobody else owns it.
        std::fs::create_dir(&path)
            .map_err(|_| err("Could not create a temporary directory for OpenTabletDriver."))?;
        Ok(TempDir(path))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Exports OpenTabletDriver's settings, binds the four ExpressKeys of `tablet`, loads the
/// result and saves it as the daemon's defaults so it survives restarts.
pub fn apply_shortcuts<S: AsRef<str>>(
    otd: &dyn Otd,
    tablet: &str,
    shortcuts: &[S],
) -> Result<(), OtdError> {
    let normalized = normalize_shortcuts(shortcuts)?;
    let dir = TempDir::new()?;
    let path = dir.path().join("settings.json");
    let path_arg = path.to_string_lossy().into_owned();

    otd.run(&["save", &path_arg])?;
    let settings: Value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .ok_or_else(|| err("Could not read OpenTabletDriver settings."))?;
    if !settings.is_object() {
        return Err(err("OpenTabletDriver returned an invalid settings file."));
    }
    let updated = update_settings(&settings, tablet, &normalized)?;
    let text = serde_json::to_string_pretty(&updated).expect("JSON values serialize") + "\n";
    std::fs::write(&path, text)
        .map_err(|_| err("Could not write the temporary OpenTabletDriver settings."))?;
    otd.run(&["load", &path_arg])?;
    otd.run(&["save-defaults"])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn sample_settings() -> Value {
        json!({
            "Revision": "0.6.8.1",
            "Profiles": [
                {
                    "Tablet": "Other tablet",
                    "Bindings": {"AuxButtons": [null, null, null, null]},
                },
                {
                    "Tablet": "Wacom CTL-4100WL",
                    "OutputMode": {"Path": "ArtistMode", "Enable": true},
                    "Bindings": {
                        "PenButtons": [{"Path": "PenBinding", "Settings": [], "Enable": true}],
                        "AuxButtons": [null, null, null, null, {"Path": "CenterButton"}],
                    },
                },
            ],
            "Tools": [{"Path": "KeepThisTool"}],
        })
    }

    #[test]
    fn normalize_shortcuts_accepts_aliases_and_disabled_buttons() {
        assert_eq!(
            normalize_shortcuts(&["ctrl+z", "control+shift+z", "b", ""]).unwrap(),
            ["Control+Z", "Control+Shift+Z", "B", ""].map(String::from)
        );
        assert_eq!(normalize_shortcut(" super+f12 ").unwrap(), "Super+F12");
        assert_eq!(normalize_shortcut("alt+tab").unwrap(), "Alt+Tab");
        assert_eq!(normalize_shortcut("f25").unwrap(), "F25");
    }

    #[test]
    fn normalize_shortcuts_rejects_invalid_values() {
        let e = normalize_shortcut("Control+Z; rm file").unwrap_err();
        assert_eq!(e.0, "Invalid shortcut: Control+Z; rm file");
        assert!(normalize_shortcut("Control++Z").is_err());
        assert!(normalize_shortcut("1+A").is_err());
        assert!(normalize_shortcut("A+B+C+D+E+F+G").is_err());
        assert!(normalize_shortcut(&"A".repeat(129)).is_err());
        let e = normalize_shortcuts(&["B"]).unwrap_err();
        assert_eq!(e.0, "Exactly 4 ExpressKey shortcuts are required.");
    }

    #[test]
    fn update_settings_changes_only_four_expresskeys() {
        let original = sample_settings();
        let updated = update_settings(
            &original,
            "wacom ctl-4100wl",
            &["Control+Z", "Control+Shift+Z", "B", "E"],
        )
        .unwrap();

        assert_eq!(original, sample_settings());
        let profile = &updated["Profiles"][1];
        let buttons = &profile["Bindings"]["AuxButtons"];
        assert_eq!(
            buttons[0],
            json!({
                "Path": MULTI_KEY_BINDING_PATH,
                "Settings": [{"Property": "Keys", "Value": "Control+Z"}],
                "Enable": true,
            })
        );
        assert_eq!(buttons[1]["Settings"][0]["Value"], "Control+Shift+Z");
        assert_eq!(buttons[2]["Path"], KEY_BINDING_PATH);
        assert_eq!(
            buttons[2]["Settings"],
            json!([{"Property": "Key", "Value": "B"}])
        );
        assert_eq!(
            buttons[3]["Settings"],
            json!([{"Property": "Key", "Value": "E"}])
        );
        assert_eq!(buttons[4], json!({"Path": "CenterButton"}));
        assert_eq!(
            profile["Bindings"]["PenButtons"],
            original["Profiles"][1]["Bindings"]["PenButtons"]
        );
        assert_eq!(profile["OutputMode"], original["Profiles"][1]["OutputMode"]);
        assert_eq!(updated["Profiles"][0], original["Profiles"][0]);
        assert_eq!(updated["Tools"], original["Tools"]);
    }

    #[test]
    fn update_settings_can_disable_buttons() {
        let updated =
            update_settings(&sample_settings(), "Wacom CTL-4100WL", &["B", "", "", "E"]).unwrap();
        let buttons = &updated["Profiles"][1]["Bindings"]["AuxButtons"];
        assert_eq!(buttons[1], Value::Null);
        assert_eq!(buttons[2], Value::Null);
        assert_eq!(buttons[4], json!({"Path": "CenterButton"}));
    }

    #[test]
    fn read_shortcuts_supports_single_and_multi_key_bindings() {
        let settings = update_settings(
            &sample_settings(),
            "Wacom CTL-4100WL",
            &["Control+Z", "B", "", "E"],
        )
        .unwrap();
        assert_eq!(
            read_shortcuts(&settings, "Wacom CTL-4100WL").unwrap(),
            ["Control+Z", "B", "", "E"].map(String::from)
        );
    }

    #[test]
    fn update_settings_rejects_missing_or_unsupported_profiles() {
        let e = update_settings(&sample_settings(), "Missing", &["B"; 4]).unwrap_err();
        assert_eq!(e.0, "OpenTabletDriver has no profile for 'Missing'.");

        let mut settings = sample_settings();
        settings["Profiles"][1]["Bindings"]["AuxButtons"] = json!([null, null]);
        let e = update_settings(&settings, "Wacom CTL-4100WL", &["B"; 4]).unwrap_err();
        assert_eq!(
            e.0,
            "The profile for 'Wacom CTL-4100WL' does not expose four ExpressKeys."
        );

        let e =
            update_settings(&json!({"Profiles": 1}), "Wacom CTL-4100WL", &["B"; 4]).unwrap_err();
        assert_eq!(e.0, "OpenTabletDriver returned an invalid settings file.");
    }

    struct Fake {
        calls: RefCell<Vec<Vec<String>>>,
        tablets: &'static str,
        /// What `load` found in the settings file it was given.
        loaded: RefCell<Option<Value>>,
    }

    impl Fake {
        fn new(tablets: &'static str) -> Self {
            Fake {
                calls: RefCell::new(vec![]),
                tablets,
                loaded: RefCell::new(None),
            }
        }
    }

    impl Otd for Fake {
        fn run(&self, args: &[&str]) -> Result<String, OtdError> {
            self.calls
                .borrow_mut()
                .push(args.iter().map(|s| s.to_string()).collect());
            match args {
                ["gettablets"] => Ok(self.tablets.to_string()),
                ["save", path] => {
                    std::fs::write(path, sample_settings().to_string()).unwrap();
                    Ok(String::new())
                }
                ["load", path] => {
                    let raw = std::fs::read_to_string(path).unwrap();
                    *self.loaded.borrow_mut() = Some(serde_json::from_str(&raw).unwrap());
                    Ok(String::new())
                }
                ["save-defaults"] => Ok(String::new()),
                _ => panic!("unexpected otd call: {args:?}"),
            }
        }
    }

    #[test]
    fn apply_shortcuts_loads_and_persists_updated_settings() {
        let otd = Fake::new("");
        apply_shortcuts(
            &otd,
            "Wacom CTL-4100WL",
            &["ctrl+z", "Control+Shift+Z", "B", "E"],
        )
        .unwrap();

        let calls = otd.calls.borrow();
        let verbs: Vec<&str> = calls.iter().map(|c| c[0].as_str()).collect();
        assert_eq!(verbs, ["save", "load", "save-defaults"]);
        assert_eq!(calls[0][1], calls[1][1], "load reads the file save wrote");
        let loaded = otd.loaded.borrow().clone().unwrap();
        assert_eq!(
            read_shortcuts(&loaded, "Wacom CTL-4100WL").unwrap(),
            ["Control+Z", "Control+Shift+Z", "B", "E"].map(String::from)
        );
        assert!(
            !Path::new(&calls[0][1]).exists(),
            "the temporary settings file is removed"
        );
    }

    #[test]
    fn apply_shortcuts_rejects_invalid_shortcuts_before_calling_otd() {
        let otd = Fake::new("");
        let e = apply_shortcuts(&otd, "Wacom CTL-4100WL", &["B", "C;D", "", ""]).unwrap_err();
        assert_eq!(e.0, "Invalid shortcut: C;D");
        assert!(otd.calls.borrow().is_empty());
    }

    #[test]
    fn select_driver_tablet_needs_exactly_one_tablet() {
        let one = Fake::new("Wacom CTL-4100WL (Vendor/Product IDs: 1386/888)\n");
        assert_eq!(select_driver_tablet(&one).unwrap(), "Wacom CTL-4100WL");

        let none = Fake::new("\n");
        assert!(select_driver_tablet(&none)
            .unwrap_err()
            .0
            .starts_with("No tablet is connected to OpenTabletDriver."));

        let two = Fake::new("A (Vendor/Product IDs: 1/2)\nB (Vendor/Product IDs: 3/4)\n");
        assert!(select_driver_tablet(&two)
            .unwrap_err()
            .0
            .starts_with("More than one tablet is active"));
    }

    #[test]
    fn system_otd_reports_missing_executable() {
        let result = run_otd(Some(OsStr::new("/hyprtablet-empty-path")), &["gettablets"]);
        assert_eq!(
            result.unwrap_err().0,
            "OpenTabletDriver is not installed. Install the 'opentabletdriver' package first."
        );
    }
}
