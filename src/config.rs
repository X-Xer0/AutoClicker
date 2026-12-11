use serde::{Deserialize, Serialize};
use std::fmt;
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Button {
    Left,
    Right,
    Middle,
}

impl Button {
    pub fn as_str(&self) -> &'static str {
        match self {
            Button::Left => "left",
            Button::Right => "right",
            Button::Middle => "middle",
        }
    }
    pub fn parse(s: &str) -> Result<Button, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "left" => Ok(Button::Left),
            "right" => Ok(Button::Right),
            "middle" => Ok(Button::Middle),
            other => Err(format!(
                "invalid button '{other}' (expected left, right or middle)"
            )),
        }
    }
}

impl fmt::Display for Button {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClickType {
    #[serde(rename = "single")]
    Single,
    #[serde(rename = "double")]
    Double,
    #[serde(rename = "triple")]
    Triple,
    #[serde(rename = "hold_down")]
    HoldDown,
}

impl ClickType {
    pub fn as_str(&self) -> &'static str {
        match self {
            ClickType::Single => "single",
            ClickType::Double => "double",
            ClickType::Triple => "triple",
            ClickType::HoldDown => "hold_down",
        }
    }
    pub fn parse(s: &str) -> Result<ClickType, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "single" => Ok(ClickType::Single),
            "double" => Ok(ClickType::Double),
            "triple" => Ok(ClickType::Triple),
            "hold_down" | "hold" => Ok(ClickType::HoldDown),
            other => Err(format!(
                "invalid click type '{other}' (expected single, double, triple or hold_down)"
            )),
        }
    }
}

impl fmt::Display for ClickType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LocMode {
    Current,
    Fixed,
}

impl LocMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            LocMode::Current => "current",
            LocMode::Fixed => "fixed",
        }
    }
    pub fn parse(s: &str) -> Result<LocMode, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "current" => Ok(LocMode::Current),
            "fixed" => Ok(LocMode::Fixed),
            other => Err(format!(
                "invalid location mode '{other}' (expected current or fixed)"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceTarget {
    Any,
    Id(i32),
}

impl WorkspaceTarget {
    pub fn parse_str(s: &str) -> Result<WorkspaceTarget, String> {
        let t = s.trim();
        if t.eq_ignore_ascii_case("any") {
            Ok(WorkspaceTarget::Any)
        } else if let Ok(id) = t.parse::<i32>() {
            Ok(WorkspaceTarget::Id(id))
        } else {
            Err(format!(
                "invalid workspace '{s}' (expected 'any' or a workspace id)"
            ))
        }
    }
    pub fn as_json(&self) -> serde_json::Value {
        match self {
            WorkspaceTarget::Any => serde_json::Value::String("any".to_string()),
            WorkspaceTarget::Id(id) => serde_json::Value::from(*id),
        }
    }
    #[allow(dead_code)]
    pub fn label(&self) -> String {
        match self {
            WorkspaceTarget::Any => "All Workspaces (Any)".to_string(),
            WorkspaceTarget::Id(id) => format!("Workspace {id}"),
        }
    }
}

/// Parse human-readable interval strings into seconds.
/// Examples: '100ms' -> 0.1, '0.5s' -> 0.5, '10Hz' -> 0.1, '2m' -> 120.0.
/// Bare numbers >= 10 without a decimal point are treated as milliseconds,
/// matching the Python CLI ('100' -> 0.1, '9' -> 9 seconds).
pub fn parse_interval(interval_str: &str) -> Result<Duration, String> {
    let s = interval_str.trim().to_ascii_lowercase();
    if s.is_empty() {
        return Err("empty interval".to_string());
    }
    let secs: f64 = if let Some(v) = s.strip_suffix("ms") {
        parse_num(v, interval_str)? / 1000.0
    } else if let Some(v) = s.strip_suffix("hz") {
        let hz = parse_num(v, interval_str)?;
        if hz <= 0.0 {
            return Err(format!(
                "invalid interval '{interval_str}': Hz value must be > 0"
            ));
        }
        1.0 / hz
    } else if let Some(v) = s.strip_suffix('s') {
        parse_num(v, interval_str)?
    } else if let Some(v) = s.strip_suffix('m') {
        parse_num(v, interval_str)? * 60.0
    } else {
        let val = parse_num(&s, interval_str)?;
        if val >= 10.0 && !s.contains('.') {
            val / 1000.0
        } else {
            val
        }
    };
    if !secs.is_finite() || secs <= 0.0 {
        return Err(format!(
            "invalid interval '{interval_str}': must be a finite value > 0"
        ));
    }
    Ok(Duration::from_secs_f64(secs))
}

fn parse_num(v: &str, whole: &str) -> Result<f64, String> {
    v.trim()
        .parse::<f64>()
        .map_err(|_| format!("invalid interval '{whole}'"))
}

/// Parse a CLI location string: 'current' or 'X,Y'.
pub fn parse_location(s: &str) -> Result<(LocMode, i32, i32), String> {
    let t = s.trim();
    if t.eq_ignore_ascii_case("current") {
        return Ok((LocMode::Current, 0, 0));
    }
    if let Some((a, b)) = t.split_once(',') {
        let x: i32 = a
            .trim()
            .parse()
            .map_err(|_| format!("invalid location '{s}': X must be an integer"))?;
        let y: i32 = b
            .trim()
            .parse()
            .map_err(|_| format!("invalid location '{s}': Y must be an integer"))?;
        return Ok((LocMode::Fixed, x, y));
    }
    Err(format!(
        "invalid location '{s}' (expected 'current' or 'X,Y')"
    ))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub interval: Duration,
    pub button: Button,
    pub click_type: ClickType,
    pub location_mode: LocMode,
    pub fixed_x: i32,
    pub fixed_y: i32,
    /// 0 = infinite, N = stop after N click actions.
    pub target_clicks: u64,
    pub start_delay: Duration,
    pub target_workspace: WorkspaceTarget,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            interval: Duration::from_millis(100),
            button: Button::Left,
            click_type: ClickType::Single,
            location_mode: LocMode::Current,
            fixed_x: 0,
            fixed_y: 0,
            target_clicks: 0,
            start_delay: Duration::ZERO,
            target_workspace: WorkspaceTarget::Any,
        }
    }
}

pub const MIN_INTERVAL: Duration = Duration::from_millis(1);

impl Config {
    pub fn validate(&self) -> Result<(), String> {
        if self.interval < MIN_INTERVAL {
            return Err(format!(
                "invalid interval {}ms: minimum is 1ms",
                self.interval.as_millis()
            ));
        }
        Ok(())
    }
}

/// One saved GUI profile. Field names and string values match the Python
/// profiles.json format exactly so existing files load unchanged.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Profile {
    #[serde(default)]
    pub interval: String,
    #[serde(default)]
    pub unit: String,
    #[serde(default)]
    pub button: String,
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub loc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delay: Option<String>,
}

impl Profile {
    fn minimal(interval: &str, unit: &str) -> Profile {
        Profile {
            interval: interval.to_string(),
            unit: unit.to_string(),
            button: "left".to_string(),
            action: "single".to_string(),
            loc: "current".to_string(),
            ..Default::default()
        }
    }
}

/// Ordered profile list: order matches the Python GUI combobox order.
pub type Profiles = Vec<(String, Profile)>;

pub fn default_profiles() -> Profiles {
    vec![
        (
            "Gaming Hyper (20ms)".to_string(),
            Profile::minimal("20", "ms"),
        ),
        (
            "Fast Clicker (50ms)".to_string(),
            Profile::minimal("50", "ms"),
        ),
        ("AFK Farmer (1s)".to_string(), Profile::minimal("1", "sec")),
    ]
}

pub fn profiles_to_json_value(profiles: &[(String, Profile)]) -> serde_json::Value {
    let mut obj = serde_json::Map::new();
    for (name, p) in profiles {
        obj.insert(
            name.clone(),
            serde_json::to_value(p).unwrap_or(serde_json::Value::Null),
        );
    }
    serde_json::Value::Object(obj)
}

pub fn profiles_dir() -> PathBuf {
    let base = match std::env::var_os("XDG_CONFIG_HOME") {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => {
            let home = std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("."));
            home.join(".config")
        }
    };
    base.join("hypr-autoclicker")
}

pub fn profiles_file() -> PathBuf {
    profiles_dir().join("profiles.json")
}

/// Load profiles tolerantly: a broken file yields an empty map plus an
/// error message; individual bad entries are skipped.
pub fn load_profiles() -> (Profiles, Option<String>) {
    let path = profiles_file();
    let text = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Vec::new(), None),
        Err(e) => return (Vec::new(), Some(format!("could not read profiles: {e}"))),
    };
    let value: serde_json::Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            return (
                Vec::new(),
                Some(format!("could not parse profiles.json: {e}")),
            )
        }
    };
    let obj = match value.as_object() {
        Some(o) => o.clone(),
        None => {
            return (
                Vec::new(),
                Some("profiles.json is not a JSON object".into()),
            )
        }
    };
    let mut out: Profiles = Vec::new();
    let mut skipped = 0usize;
    for (name, v) in obj {
        match serde_json::from_value::<Profile>(v) {
            Ok(p) => {
                out.push((name, p));
            }
            Err(_) => skipped += 1,
        }
    }
    let err = if skipped > 0 {
        Some(format!("skipped {skipped} invalid profile(s)"))
    } else {
        None
    };
    (out, err)
}

/// Write profiles atomically: temp file in the same directory, then rename.
pub fn save_profiles(profiles: &Profiles) -> Result<(), String> {
    let dir = profiles_dir();
    if !dir.exists() {
        fs::create_dir_all(&dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
    }
    let text = serde_json::to_string_pretty(&profiles_to_json_value(profiles))
        .map_err(|e| e.to_string())?;
    let tmp = dir.join(format!("profiles.json.tmp.{}", std::process::id()));
    {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp)
            .map_err(|e| format!("could not write {}: {e}", tmp.display()))?;
        f.write_all(text.as_bytes())
            .map_err(|e| format!("could not write profiles: {e}"))?;
        let _ = f.sync_all();
    }
    fs::rename(&tmp, profiles_file()).map_err(|e| format!("could not save profiles: {e}"))?;
    Ok(())
}

/// If no profiles file exists, write the built-in defaults like the Python GUI.
pub fn ensure_default_profiles() {
    let path = profiles_file();
    if !path.exists() {
        let _ = save_profiles(&default_profiles());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_interval_table() {
        let ms = |s: &str| parse_interval(s).unwrap();
        assert_eq!(ms("100ms"), Duration::from_millis(100));
        assert_eq!(ms("0.5s"), Duration::from_millis(500));
        assert_eq!(ms("10Hz"), Duration::from_millis(100));
        assert_eq!(ms("2m"), Duration::from_secs(120));
        assert_eq!(ms("20hz"), Duration::from_millis(50));
        // Bare-number quirk preserved from Python.
        assert_eq!(ms("100"), Duration::from_millis(100));
        assert_eq!(ms("10"), Duration::from_millis(10));
        assert_eq!(ms("9"), Duration::from_secs(9));
        assert_eq!(ms("1.5"), Duration::from_millis(1500));
        assert_eq!(ms(" 50MS "), Duration::from_millis(50));
    }

    #[test]
    fn parse_interval_rejects_bad() {
        for bad in [
            "0ms", "0Hz", "-5s", "-100", "infs", "nans", "abc", "", "ms", "10x",
        ] {
            assert!(parse_interval(bad).is_err(), "expected rejection: {bad:?}");
        }
        // Sub-millisecond parses, but Config validation rejects it.
        let tiny = parse_interval("2000Hz").unwrap();
        let c = Config {
            interval: tiny,
            ..Default::default()
        };
        assert!(c.validate().is_err());
    }

    #[test]
    fn location_and_workspace_parse() {
        assert_eq!(parse_location("current").unwrap().0, LocMode::Current);
        let (m, x, y) = parse_location("960,540").unwrap();
        assert_eq!((m, x, y), (LocMode::Fixed, 960, 540));
        assert_eq!(parse_location(" -5 , 10 ").unwrap().1, -5);
        assert!(parse_location("foo").is_err());
        assert!(parse_location("1,2,3").is_err());
        assert_eq!(
            WorkspaceTarget::parse_str("any").unwrap(),
            WorkspaceTarget::Any
        );
        assert_eq!(
            WorkspaceTarget::parse_str("2").unwrap(),
            WorkspaceTarget::Id(2)
        );
        assert!(WorkspaceTarget::parse_str("foo").is_err());
    }

    #[test]
    fn default_profiles_match_python() {
        let m = default_profiles();
        assert_eq!(m.len(), 3);
        assert_eq!(m[0].0, "Gaming Hyper (20ms)");
        assert_eq!(
            (m[0].1.interval.as_str(), m[0].1.unit.as_str()),
            ("20", "ms")
        );
        let text = serde_json::to_string(&profiles_to_json_value(&m)).unwrap();
        for name in [
            "Gaming Hyper (20ms)",
            "Fast Clicker (50ms)",
            "AFK Farmer (1s)",
        ] {
            assert!(text.contains(name), "missing {name}");
        }
        // Serialized minimal profiles have no x/y keys, like Python defaults.
        assert!(!text.contains("\"x\""));
    }

    #[test]
    fn profile_python_shape_roundtrip() {
        let py = r#"{"Fast Clicker (50ms)":{"interval":"50","unit":"ms","button":"left","action":"single","loc":"current","x":"960","y":"540","workspace":"Workspace 2","repeat":"count","count":"100","delay":"0.5"}}"#;
        let v: serde_json::Value = serde_json::from_str(py).unwrap();
        let p: Profile = serde_json::from_value(v["Fast Clicker (50ms)"].clone()).unwrap();
        assert_eq!(p.x.as_deref(), Some("960"));
        assert_eq!(p.workspace.as_deref(), Some("Workspace 2"));
        assert_eq!(p.delay.as_deref(), Some("0.5"));
        let back = profiles_to_json_value(&[("Fast Clicker (50ms)".to_string(), p)]);
        let text = serde_json::to_string(&back).unwrap();
        assert!(text.contains("\"workspace\":\"Workspace 2\""));
    }
}
