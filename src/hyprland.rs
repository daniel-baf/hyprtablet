//! Talks to Hyprland through `hyprctl`. All calls go through the [`Hyprctl`] trait so tests use fakes.

use serde_json::Value;
use std::fmt;
use std::io::Read;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub const HYPRCTL_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HyprlandError(pub String);

impl fmt::Display for HyprlandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for HyprlandError {}

fn err(msg: impl Into<String>) -> HyprlandError {
    HyprlandError(msg.into())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Monitor {
    pub name: String,
    pub description: String,
    pub width: i64,
    pub height: i64,
    pub x: i64,
    pub y: i64,
    pub scale: f64,
    pub transform: i64,
    pub focused: bool,
}

impl Monitor {
    pub fn label(&self) -> String {
        let focused = if self.focused { " focused" } else { "" };
        format!(
            "{} - {}x{} at {},{}{}",
            self.name, self.width, self.height, self.x, self.y, focused
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tablet {
    pub name: String,
    pub kind: String,
}

impl Tablet {
    pub fn label(&self) -> String {
        format!("{} ({})", self.name, self.kind)
    }
}

/// Abstraction over the `hyprctl` executable.
pub trait Hyprctl {
    fn run(&self, args: &[&str]) -> Result<String, HyprlandError>;
}

/// Real implementation that spawns `hyprctl`.
pub struct SystemHyprctl;

impl Hyprctl for SystemHyprctl {
    fn run(&self, args: &[&str]) -> Result<String, HyprlandError> {
        let mut child = Command::new("hyprctl")
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    err("hyprctl was not found in PATH.")
                } else {
                    err(e.to_string())
                }
            })?;
        let read = |mut pipe: Box<dyn Read + Send>| {
            thread::spawn(move || {
                let mut buf = String::new();
                let _ = pipe.read_to_string(&mut buf);
                buf
            })
        };
        let out = read(Box::new(child.stdout.take().expect("piped stdout")));
        let errp = read(Box::new(child.stderr.take().expect("piped stderr")));

        let start = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break s,
                Ok(None) if start.elapsed() >= HYPRCTL_TIMEOUT => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(err(format!(
                        "hyprctl {} timed out after {} seconds.",
                        args.join(" "),
                        HYPRCTL_TIMEOUT.as_secs_f64()
                    )));
                }
                Ok(None) => thread::sleep(Duration::from_millis(5)),
                Err(e) => return Err(err(e.to_string())),
            }
        };
        let stdout = out.join().unwrap_or_default();
        let stderr = errp.join().unwrap_or_default();
        if !status.success() {
            let (e, o) = (stderr.trim(), stdout.trim());
            let msg = if !e.is_empty() {
                e
            } else if !o.is_empty() {
                o
            } else {
                "hyprctl command failed."
            };
            return Err(err(msg));
        }
        Ok(stdout)
    }
}

pub fn is_hyprland_session() -> bool {
    std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some_and(|v| !v.is_empty())
}

/// Python-style truthiness of a JSON value.
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// `str(value)` for a truthy value, `""` otherwise (mirrors `str(x or "")`).
fn text(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(v) if truthy(v) => v.to_string(),
        _ => String::new(),
    }
}

fn as_int(v: Option<&Value>, default: i64) -> i64 {
    match v {
        Some(Value::Number(n)) => n
            .as_i64()
            .or_else(|| n.as_f64().filter(|f| f.is_finite()).map(|f| f as i64))
            .unwrap_or(default),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(default),
        Some(Value::Bool(b)) => i64::from(*b),
        _ => default,
    }
}

fn as_float(v: Option<&Value>, default: f64) -> f64 {
    match v {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(default),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(default),
        Some(Value::Bool(b)) => f64::from(u8::from(*b)),
        _ => default,
    }
}

pub fn list_monitors(ctl: &dyn Hyprctl) -> Result<Vec<Monitor>, HyprlandError> {
    let raw = ctl.run(&["monitors", "-j"])?;
    let payload: Value =
        serde_json::from_str(&raw).map_err(|_| err("Could not parse hyprctl monitors JSON."))?;
    let Value::Array(items) = payload else {
        return Err(err("Unexpected hyprctl monitors JSON format."));
    };
    Ok(items
        .iter()
        .filter_map(|item| {
            let item = item.as_object()?;
            let name = text(item.get("name"));
            if name.is_empty() {
                return None;
            }
            Some(Monitor {
                name,
                description: text(item.get("description")),
                width: as_int(item.get("width"), 0),
                height: as_int(item.get("height"), 0),
                x: as_int(item.get("x"), 0),
                y: as_int(item.get("y"), 0),
                scale: as_float(item.get("scale"), 1.0),
                transform: as_int(item.get("transform"), 0),
                focused: item.get("focused").is_some_and(truthy),
            })
        })
        .collect())
}

pub fn list_tablets(ctl: &dyn Hyprctl) -> Result<Vec<Tablet>, HyprlandError> {
    let raw = ctl.run(&["devices", "-j"])?;
    let payload: Value =
        serde_json::from_str(&raw).map_err(|_| err("Could not parse hyprctl devices JSON."))?;
    let Value::Object(payload) = payload else {
        return Err(err("Unexpected hyprctl devices JSON format."));
    };
    let Some(Value::Array(items)) = payload.get("tablets") else {
        return Ok(Vec::new());
    };
    Ok(items
        .iter()
        .filter_map(|item| {
            let item = item.as_object()?;
            let mut name = text(item.get("name"));
            if name.is_empty() {
                name = text(item.get("type"));
            }
            if name.is_empty() {
                name = "Unnamed tablet".into();
            }
            let mut kind = text(item.get("type"));
            if kind.is_empty() {
                kind = "tablet".into();
            }
            Some(Tablet { name, kind })
        })
        .collect())
}

pub fn get_current_output(ctl: &dyn Hyprctl) -> Result<String, HyprlandError> {
    let raw = ctl.run(&["getoption", "input:tablet:output"])?;
    for line in raw.lines() {
        if let Some(rest) = line.strip_prefix("str:") {
            let value = rest.trim();
            return Ok(if value == "[[EMPTY]]" { "" } else { value }.to_string());
        }
    }
    Ok(String::new())
}

/// What the tablet is mapped to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mapping {
    /// The whole desktop (no output, no region).
    Full,
    /// A single output, via `input:tablet:output`.
    Output(String),
    /// A rectangle in layout coordinates, via `input:tablet:region_position/region_size`.
    Region(IRect),
}

/// Integer rectangle in layout coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IRect {
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
}

const OPT_OUTPUT: &str = "input:tablet:output";
const OPT_REGION_POS: &str = "input:tablet:region_position";
const OPT_REGION_SIZE: &str = "input:tablet:region_size";

/// Parses `vec2: [x, y]` from `hyprctl getoption`.
fn get_vec2(ctl: &dyn Hyprctl, option: &str) -> Result<(i64, i64), HyprlandError> {
    let raw = ctl.run(&["getoption", option])?;
    for line in raw.lines() {
        if let Some(rest) = line.strip_prefix("vec2:") {
            let nums: Vec<i64> = rest
                .trim()
                .trim_matches(|c| c == '[' || c == ']')
                .split(',')
                .filter_map(|n| n.trim().parse::<f64>().ok())
                .map(|f| f as i64)
                .collect();
            if let [x, y] = nums[..] {
                return Ok((x, y));
            }
        }
    }
    Ok((0, 0))
}

/// Reads the current tablet mapping. The region is only read when no output is set.
pub fn get_current_mapping(ctl: &dyn Hyprctl) -> Result<Mapping, HyprlandError> {
    let output = get_current_output(ctl)?;
    if !output.is_empty() {
        return Ok(Mapping::Output(output));
    }
    let (x, y) = get_vec2(ctl, OPT_REGION_POS)?;
    let (w, h) = get_vec2(ctl, OPT_REGION_SIZE)?;
    if w <= 0 || h <= 0 {
        return Ok(Mapping::Full);
    }
    let region = IRect { x, y, w, h };
    // A region covering every monitor maps the same area as no region at all. Lua configs
    // can only write Full Desktop that way, so it reads back as Full.
    if desktop_region(&list_monitors(ctl)?) == Some(region) {
        return Ok(Mapping::Full);
    }
    Ok(Mapping::Region(region))
}

/// Bounding box of every monitor in layout coordinates, or `None` without monitors.
fn desktop_region(monitors: &[Monitor]) -> Option<IRect> {
    let rects: Vec<_> = monitors.iter().map(crate::layout::effective_rect).collect();
    crate::layout::bounding_box(&rects).map(|b| IRect {
        x: b.x as i64,
        y: b.y as i64,
        w: b.w as i64,
        h: b.h as i64,
    })
}

/// Turns the region off. Lua configs refuse `0 0` (the "off" value) as out of range, so
/// there the region is set to cover every monitor, which maps the same area.
fn reset_region(ctl: &dyn Hyprctl) -> Result<(), HyprlandError> {
    set_option(ctl, OPT_REGION_POS, "0 0")?;
    match set_option(ctl, OPT_REGION_SIZE, "0 0") {
        Err(e) if e.0.contains("out of range") => {
            let Some(r) = desktop_region(&list_monitors(ctl)?) else {
                return Err(e);
            };
            set_option(ctl, OPT_REGION_POS, &format!("{} {}", r.x, r.y))?;
            set_option(ctl, OPT_REGION_SIZE, &format!("{} {}", r.w, r.h))
        }
        other => other,
    }
}

/// Sets one option with `keyword`, falling back to `eval` on Lua configs.
fn set_option(ctl: &dyn Hyprctl, option: &str, value: &str) -> Result<(), HyprlandError> {
    let mut response = ctl.run(&["keyword", option, value])?.trim().to_string();
    if response.contains("non-legacy parsers") || response == "unknown request" {
        // Lua configs (hyprland.lua) reject `keyword`; hyprctl still exits 0.
        // Older releases explain "non-legacy parsers"; 0.57+ says "unknown request".
        let expr = lua_config_expr(option, value);
        response = ctl.run(&["eval", &expr])?.trim().to_string();
    }
    if response != "ok" {
        return Err(err(if response.is_empty() {
            "hyprctl did not confirm the tablet mapping."
        } else {
            &response
        }));
    }
    Ok(())
}

/// `input:tablet:output` + `"DP-3"` -> `hl.config({ input = { tablet = { output = "DP-3" } } })`.
fn lua_config_expr(option: &str, value: &str) -> String {
    let key = option.rsplit(':').next().unwrap_or(option);
    let lua_value = serde_json::to_string(value).expect("string serializes");
    format!("hl.config({{ input = {{ tablet = {{ {key} = {lua_value} }} }} }})")
}

/// Maps the tablet to `output`, or to the full desktop when `None`.
pub fn apply_output(ctl: &dyn Hyprctl, output: Option<&str>) -> Result<(), HyprlandError> {
    apply_mapping(
        ctl,
        &output.map_or(Mapping::Full, |o| Mapping::Output(o.to_string())),
    )
}

/// Applies `target`, issuing only the commands needed to reach it.
pub fn apply_mapping(ctl: &dyn Hyprctl, target: &Mapping) -> Result<(), HyprlandError> {
    if let Mapping::Output(output) = target {
        if !list_monitors(ctl)?.iter().any(|m| &m.name == output) {
            return Err(err(format!("Output is not currently connected: {output}")));
        }
    }

    let current = get_current_mapping(ctl)?;
    if &current == target {
        return Ok(());
    }

    match target {
        Mapping::Output(name) => set_option(ctl, OPT_OUTPUT, name)?,
        Mapping::Full => {
            if matches!(current, Mapping::Output(_)) {
                set_option(ctl, OPT_OUTPUT, "")?;
            }
            if matches!(current, Mapping::Region(_)) {
                reset_region(ctl)?;
            }
        }
        Mapping::Region(r) => {
            if matches!(current, Mapping::Output(_)) {
                set_option(ctl, OPT_OUTPUT, "")?;
            }
            set_option(ctl, OPT_REGION_POS, &format!("{} {}", r.x, r.y))?;
            set_option(ctl, OPT_REGION_SIZE, &format!("{} {}", r.w, r.h))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// Fake runner: answers by matching the exact args; any other call fails the test.
    struct Fake {
        calls: RefCell<Vec<Vec<String>>>,
        answers: Vec<(Vec<&'static str>, Result<String, HyprlandError>)>,
    }

    impl Fake {
        fn new(answers: Vec<(Vec<&'static str>, &str)>) -> Self {
            Fake {
                calls: RefCell::new(vec![]),
                answers: answers
                    .into_iter()
                    .map(|(a, r)| (a, Ok(r.to_string())))
                    .collect(),
            }
        }
        fn calls(&self) -> Vec<Vec<String>> {
            self.calls.borrow().clone()
        }
    }

    impl Hyprctl for Fake {
        fn run(&self, args: &[&str]) -> Result<String, HyprlandError> {
            self.calls
                .borrow_mut()
                .push(args.iter().map(|s| s.to_string()).collect());
            self.answers
                .iter()
                .find(|(a, _)| a.as_slice() == args)
                .map(|(_, r)| r.clone())
                .unwrap_or_else(|| panic!("unexpected hyprctl call: {args:?}"))
        }
    }

    fn v(args: &[&str]) -> Vec<String> {
        args.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn list_monitors_skips_invalid_entries_and_defaults_bad_values() {
        let payload = r#"[
            {"name": "HDMI-A-1", "width": "1920", "height": "bad", "scale": "bad"},
            {"width": 1280},
            "not a monitor"
        ]"#;
        let ctl = Fake::new(vec![(vec!["monitors", "-j"], payload)]);
        let monitors = list_monitors(&ctl).unwrap();
        assert_eq!(monitors.len(), 1);
        assert_eq!(monitors[0].name, "HDMI-A-1");
        assert_eq!(monitors[0].width, 1920);
        assert_eq!(monitors[0].height, 0);
        assert_eq!(monitors[0].scale, 1.0);
    }

    #[test]
    fn list_monitors_parses_real_shape_and_label() {
        let payload = r#"[{"name":"DP-1","description":"Dell","width":2560,"height":1440,
            "x":10,"y":20,"scale":1.5,"focused":true}]"#;
        let ctl = Fake::new(vec![(vec!["monitors", "-j"], payload)]);
        let m = &list_monitors(&ctl).unwrap()[0];
        assert_eq!(m.scale, 1.5);
        assert_eq!(m.label(), "DP-1 - 2560x1440 at 10,20 focused");
    }

    #[test]
    fn list_monitors_rejects_bad_json_and_non_list() {
        let ctl = Fake::new(vec![(vec!["monitors", "-j"], "nope")]);
        assert_eq!(
            list_monitors(&ctl).unwrap_err().0,
            "Could not parse hyprctl monitors JSON."
        );
        let ctl = Fake::new(vec![(vec!["monitors", "-j"], "{}")]);
        assert_eq!(
            list_monitors(&ctl).unwrap_err().0,
            "Unexpected hyprctl monitors JSON format."
        );
    }

    #[test]
    fn list_tablets_rejects_unexpected_devices_payload() {
        let ctl = Fake::new(vec![(vec!["devices", "-j"], "[]")]);
        let e = list_tablets(&ctl).unwrap_err();
        assert!(e.0.contains("Unexpected hyprctl devices"));
    }

    #[test]
    fn list_tablets_names_defaults_and_label() {
        let payload = r#"{"tablets":[
            {"name":"Wacom","type":"tabletPad"},{"type":"tabletTool"},{},"x"]}"#;
        let ctl = Fake::new(vec![(vec!["devices", "-j"], payload)]);
        let t = list_tablets(&ctl).unwrap();
        assert_eq!(t.len(), 3);
        assert_eq!(t[0].label(), "Wacom (tabletPad)");
        assert_eq!(
            (t[1].name.as_str(), t[1].kind.as_str()),
            ("tabletTool", "tabletTool")
        );
        assert_eq!(
            (t[2].name.as_str(), t[2].kind.as_str()),
            ("Unnamed tablet", "tablet")
        );
        let ctl = Fake::new(vec![(vec!["devices", "-j"], r#"{"tablets":5}"#)]);
        assert!(list_tablets(&ctl).unwrap().is_empty());
    }

    #[test]
    fn current_output_parsing() {
        let ctl = Fake::new(vec![(
            vec!["getoption", "input:tablet:output"],
            "str: [[EMPTY]]\n",
        )]);
        assert_eq!(get_current_output(&ctl).unwrap(), "");
        let ctl = Fake::new(vec![(vec!["getoption", "input:tablet:output"], "int: 1\n")]);
        assert_eq!(get_current_output(&ctl).unwrap(), "");
    }

    #[test]
    fn apply_output_rejects_unknown_output_before_keyword() {
        let ctl = Fake::new(vec![(vec!["monitors", "-j"], r#"[{"name":"HDMI-A-1"}]"#)]);
        let e = apply_output(&ctl, Some("DP-9")).unwrap_err();
        assert!(e.0.contains("not currently connected"));
        assert_eq!(ctl.calls(), vec![v(&["monitors", "-j"])]);
    }

    #[test]
    fn apply_output_skips_keyword_when_mapping_already_matches() {
        let ctl = Fake::new(vec![
            (vec!["monitors", "-j"], r#"[{"name":"HDMI-A-1"}]"#),
            (vec!["getoption", "input:tablet:output"], "str: HDMI-A-1\n"),
        ]);
        apply_output(&ctl, Some("HDMI-A-1")).unwrap();
        assert_eq!(
            ctl.calls(),
            vec![
                v(&["monitors", "-j"]),
                v(&["getoption", "input:tablet:output"])
            ]
        );
    }

    #[test]
    fn apply_output_clears_mapping_only_when_needed() {
        let ctl = Fake::new(vec![
            (vec!["getoption", "input:tablet:output"], "str: HDMI-A-1\n"),
            (vec!["keyword", "input:tablet:output", ""], "ok\n"),
        ]);
        apply_output(&ctl, None).unwrap();
        assert_eq!(
            ctl.calls(),
            vec![
                v(&["getoption", "input:tablet:output"]),
                v(&["keyword", "input:tablet:output", ""])
            ]
        );
    }

    #[test]
    fn apply_output_falls_back_to_eval_for_lua_configs() {
        let ctl = Fake::new(vec![
            (vec!["monitors", "-j"], r#"[{"name":"DP-3"}]"#),
            (vec!["getoption", "input:tablet:output"], "str: [[EMPTY]]\n"),
            (
                vec!["getoption", "input:tablet:region_position"],
                "vec2: [0, 0]\n",
            ),
            (
                vec!["getoption", "input:tablet:region_size"],
                "vec2: [0, 0]\n",
            ),
            (
                vec!["keyword", "input:tablet:output", "DP-3"],
                "keyword can't work with non-legacy parsers. Use eval.\n",
            ),
            (
                vec![
                    "eval",
                    r#"hl.config({ input = { tablet = { output = "DP-3" } } })"#,
                ],
                "ok\n",
            ),
        ]);
        apply_output(&ctl, Some("DP-3")).unwrap();
        assert_eq!(
            ctl.calls().last().unwrap(),
            &v(&[
                "eval",
                r#"hl.config({ input = { tablet = { output = "DP-3" } } })"#
            ])
        );
    }

    #[test]
    fn apply_output_falls_back_to_eval_when_keyword_is_unknown() {
        // Hyprland 0.57+ with hyprland.lua answers `keyword` with "unknown request".
        let ctl = Fake::new(vec![
            (vec!["monitors", "-j"], r#"[{"name":"HDMI-A-1"}]"#),
            (vec!["getoption", "input:tablet:output"], "str: [[EMPTY]]\n"),
            (
                vec!["getoption", "input:tablet:region_position"],
                "vec2: [0, 0]\n",
            ),
            (
                vec!["getoption", "input:tablet:region_size"],
                "vec2: [0, 0]\n",
            ),
            (
                vec!["keyword", "input:tablet:output", "HDMI-A-1"],
                "unknown request\n",
            ),
            (
                vec![
                    "eval",
                    r#"hl.config({ input = { tablet = { output = "HDMI-A-1" } } })"#,
                ],
                "ok\n",
            ),
        ]);
        apply_output(&ctl, Some("HDMI-A-1")).unwrap();
        assert_eq!(
            ctl.calls().last().unwrap(),
            &v(&[
                "eval",
                r#"hl.config({ input = { tablet = { output = "HDMI-A-1" } } })"#
            ])
        );
    }

    #[test]
    fn apply_output_raises_when_hyprctl_does_not_confirm() {
        let ctl = Fake::new(vec![
            (vec!["getoption", "input:tablet:output"], "str: HDMI-A-1\n"),
            (
                vec!["keyword", "input:tablet:output", ""],
                "error: invalid value\n",
            ),
        ]);
        let e = apply_output(&ctl, None).unwrap_err();
        assert!(e.0.contains("invalid value"));
    }

    #[test]
    fn apply_output_reports_empty_response() {
        let ctl = Fake::new(vec![
            (vec!["getoption", "input:tablet:output"], "str: A\n"),
            (vec!["keyword", "input:tablet:output", ""], "\n"),
        ]);
        let e = apply_output(&ctl, None).unwrap_err();
        assert_eq!(e.0, "hyprctl did not confirm the tablet mapping.");
    }

    fn region_fake(output: &str, pos: &str, size: &str) -> Vec<(Vec<&'static str>, String)> {
        vec![
            (vec!["monitors", "-j"], TWO_MONITORS.to_string()),
            (vec!["getoption", "input:tablet:output"], output.to_string()),
            (
                vec!["getoption", "input:tablet:region_position"],
                pos.to_string(),
            ),
            (
                vec!["getoption", "input:tablet:region_size"],
                size.to_string(),
            ),
        ]
    }

    fn fake_with(
        extra: Vec<(Vec<&'static str>, &str)>,
        base: Vec<(Vec<&'static str>, String)>,
    ) -> Fake {
        let mut f = Fake::new(extra);
        f.answers.extend(base.into_iter().map(|(a, r)| (a, Ok(r))));
        f
    }

    #[test]
    fn current_mapping_reads_region_only_without_output() {
        let ctl = fake_with(
            vec![],
            region_fake(
                "str: [[EMPTY]]\n",
                "vec2: [10, -20]\n",
                "vec2: [3840, 1080]\n",
            ),
        );
        assert_eq!(
            get_current_mapping(&ctl).unwrap(),
            Mapping::Region(IRect {
                x: 10,
                y: -20,
                w: 3840,
                h: 1080
            })
        );
        let ctl = fake_with(
            vec![],
            region_fake("str: [[EMPTY]]\n", "vec2: [0, 0]\n", "vec2: [0, 0]\n"),
        );
        assert_eq!(get_current_mapping(&ctl).unwrap(), Mapping::Full);
        let ctl = fake_with(
            vec![],
            region_fake("str: DP-1\n", "vec2: [5, 5]\n", "vec2: [9, 9]\n"),
        );
        assert_eq!(
            get_current_mapping(&ctl).unwrap(),
            Mapping::Output("DP-1".into())
        );
        assert_eq!(ctl.calls().len(), 1);
    }

    #[test]
    fn apply_region_clears_output_then_sets_region() {
        let ctl = fake_with(
            vec![
                (vec!["keyword", "input:tablet:output", ""], "ok"),
                (vec!["keyword", "input:tablet:region_position", "0 0"], "ok"),
                (
                    vec!["keyword", "input:tablet:region_size", "3840 1080"],
                    "ok",
                ),
            ],
            region_fake("str: DP-1\n", "", ""),
        );
        apply_mapping(
            &ctl,
            &Mapping::Region(IRect {
                x: 0,
                y: 0,
                w: 3840,
                h: 1080,
            }),
        )
        .unwrap();
        let calls = ctl.calls();
        assert_eq!(calls[1], v(&["keyword", "input:tablet:output", ""]));
        assert_eq!(
            calls[2],
            v(&["keyword", "input:tablet:region_position", "0 0"])
        );
        assert_eq!(
            calls[3],
            v(&["keyword", "input:tablet:region_size", "3840 1080"])
        );
    }

    #[test]
    fn apply_region_skips_when_unchanged() {
        let ctl = fake_with(
            vec![],
            region_fake("str: [[EMPTY]]\n", "vec2: [0, 0]\n", "vec2: [3840, 1080]\n"),
        );
        apply_mapping(
            &ctl,
            &Mapping::Region(IRect {
                x: 0,
                y: 0,
                w: 3840,
                h: 1080,
            }),
        )
        .unwrap();
        assert_eq!(ctl.calls().len(), 4);
    }

    #[test]
    fn apply_full_resets_region_to_zero() {
        let ctl = fake_with(
            vec![
                (vec!["keyword", "input:tablet:region_position", "0 0"], "ok"),
                (vec!["keyword", "input:tablet:region_size", "0 0"], "ok"),
            ],
            region_fake("str: [[EMPTY]]\n", "vec2: [0, 0]\n", "vec2: [3840, 1080]\n"),
        );
        apply_mapping(&ctl, &Mapping::Full).unwrap();
        assert_eq!(ctl.calls().len(), 6);
    }

    const TWO_MONITORS: &str = r#"[
        {"name":"HDMI-A-1","width":1920,"height":1080,"x":3000,"y":255,"scale":1},
        {"name":"DP-3","width":1920,"height":1080,"x":4920,"y":0,"scale":1}]"#;

    #[test]
    fn current_mapping_reads_desktop_wide_region_as_full() {
        let ctl = fake_with(
            vec![(vec!["monitors", "-j"], TWO_MONITORS)],
            region_fake(
                "str: [[EMPTY]]\n",
                "vec2: [3000, 0]\n",
                "vec2: [3840, 1335]\n",
            ),
        );
        assert_eq!(get_current_mapping(&ctl).unwrap(), Mapping::Full);
    }

    #[test]
    fn apply_full_on_lua_maps_region_to_whole_desktop() {
        // Lua configs refuse region_size "0 0", the value that turns the region off.
        let unknown = "unknown request";
        let ctl = fake_with(
            vec![
                (vec!["monitors", "-j"], TWO_MONITORS),
                (vec!["keyword", "input:tablet:region_position", "0 0"], unknown),
                (
                    vec![
                        "eval",
                        r#"hl.config({ input = { tablet = { region_position = "0 0" } } })"#,
                    ],
                    "ok",
                ),
                (vec!["keyword", "input:tablet:region_size", "0 0"], unknown),
                (
                    vec![
                        "eval",
                        r#"hl.config({ input = { tablet = { region_size = "0 0" } } })"#,
                    ],
                    "error: error setting 'input.tablet.region_size': value out of range [1, 1] - [1e+05, 1e+05]",
                ),
                (vec!["keyword", "input:tablet:region_position", "3000 0"], unknown),
                (
                    vec![
                        "eval",
                        r#"hl.config({ input = { tablet = { region_position = "3000 0" } } })"#,
                    ],
                    "ok",
                ),
                (vec!["keyword", "input:tablet:region_size", "3840 1335"], unknown),
                (
                    vec![
                        "eval",
                        r#"hl.config({ input = { tablet = { region_size = "3840 1335" } } })"#,
                    ],
                    "ok",
                ),
            ],
            region_fake(
                "str: [[EMPTY]]\n",
                "vec2: [3000, 255]\n",
                "vec2: [1920, 1080]\n",
            ),
        );
        apply_mapping(&ctl, &Mapping::Full).unwrap();
        assert_eq!(
            ctl.calls().last().unwrap(),
            &v(&[
                "eval",
                r#"hl.config({ input = { tablet = { region_size = "3840 1335" } } })"#
            ])
        );
    }

    #[test]
    fn apply_region_uses_eval_fallback_for_lua() {
        let lua = "keyword can't work with non-legacy parsers. Use eval.";
        let ctl = fake_with(
            vec![
                (vec!["keyword", "input:tablet:region_position", "1 2"], lua),
                (
                    vec![
                        "eval",
                        r#"hl.config({ input = { tablet = { region_position = "1 2" } } })"#,
                    ],
                    "ok",
                ),
                (vec!["keyword", "input:tablet:region_size", "3 4"], lua),
                (
                    vec![
                        "eval",
                        r#"hl.config({ input = { tablet = { region_size = "3 4" } } })"#,
                    ],
                    "ok",
                ),
            ],
            region_fake("str: [[EMPTY]]\n", "vec2: [0, 0]\n", "vec2: [0, 0]\n"),
        );
        apply_mapping(
            &ctl,
            &Mapping::Region(IRect {
                x: 1,
                y: 2,
                w: 3,
                h: 4,
            }),
        )
        .unwrap();
        assert_eq!(ctl.calls().len(), 7);
    }
}
