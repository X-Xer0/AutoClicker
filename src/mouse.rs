use crate::config::{Button, ClickType};
use crate::hyprland::resolve_program;
use evdev::uinput::VirtualDevice;
use evdev::{AttributeSet, EventType, InputEvent, KeyCode, RelativeAxisCode};
use std::fs::OpenOptions;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

/// Internal click request sent to a backend. `Release` is never exposed in
/// the CLI or GUI; the engine uses it to unstick a held button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickKind {
    Single,
    Double,
    Triple,
    HoldDown,
    Release,
}

impl From<ClickType> for ClickKind {
    fn from(t: ClickType) -> ClickKind {
        match t {
            ClickType::Single => ClickKind::Single,
            ClickType::Double => ClickKind::Double,
            ClickType::Triple => ClickKind::Triple,
            ClickType::HoldDown => ClickKind::HoldDown,
        }
    }
}

impl ClickKind {
    pub fn presses(&self) -> u32 {
        match self {
            ClickKind::Single | ClickKind::HoldDown | ClickKind::Release => 1,
            ClickKind::Double => 2,
            ClickKind::Triple => 3,
        }
    }
}

#[allow(dead_code)] // name() is kept for diagnostics/future backends
pub trait MouseBackend: Send {
    fn click(&mut self, button: Button, kind: ClickKind) -> bool;
    fn is_available(&mut self) -> bool;
    fn name(&self) -> &'static str;
}

fn key_code(button: Button) -> KeyCode {
    match button {
        Button::Left => KeyCode::BTN_LEFT,
        Button::Right => KeyCode::BTN_RIGHT,
        Button::Middle => KeyCode::BTN_MIDDLE,
    }
}

pub struct UInputBackend {
    device: Option<VirtualDevice>,
    pub permission_error: bool,
    pub last_error: String,
    held: Option<Button>,
}

impl UInputBackend {
    pub fn new() -> UInputBackend {
        let mut b = UInputBackend {
            device: None,
            permission_error: false,
            last_error: String::new(),
            held: None,
        };
        b.try_build();
        b
    }

    pub fn is_uinput_writable() -> bool {
        // Opening /dev/uinput read-write is an accurate permission probe
        // (covers mode bits, group, and ACL/uaccess). It creates no device.
        OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/uinput")
            .is_ok()
    }

    fn try_build(&mut self) -> bool {
        if self.device.is_some() {
            return true;
        }
        let keys =
            AttributeSet::from_iter([KeyCode::BTN_LEFT, KeyCode::BTN_RIGHT, KeyCode::BTN_MIDDLE]);
        let axes = AttributeSet::from_iter([RelativeAxisCode::REL_X, RelativeAxisCode::REL_Y]);
        match VirtualDevice::builder()
            .map_err(|e| e.to_string())
            .and_then(|b| {
                b.name("HyprAutoClicker Virtual Mouse")
                    .with_keys(&keys)
                    .map_err(|e| e.to_string())
            })
            .and_then(|b| b.with_relative_axes(&axes).map_err(|e| e.to_string()))
            .and_then(|b| b.build().map_err(|e| e.to_string()))
        {
            Ok(dev) => {
                self.device = Some(dev);
                self.permission_error = false;
                self.last_error.clear();
                true
            }
            Err(msg) => {
                self.device = None;
                // Opening /dev/uinput as builder does fails with EACCES when
                // permissions are missing; keep the Python-style message.
                if !Self::is_uinput_writable() {
                    self.permission_error = true;
                    self.last_error = "Permission denied on /dev/uinput".to_string();
                } else {
                    self.last_error = msg;
                }
                false
            }
        }
    }

    fn emit_key(&mut self, button: Button, value: i32) -> bool {
        let dev = match &mut self.device {
            Some(d) => d,
            None => return false,
        };
        let ev = InputEvent::new(EventType::KEY.0, key_code(button).0, value);
        dev.emit(&[ev]).is_ok()
    }
}

impl MouseBackend for UInputBackend {
    fn click(&mut self, button: Button, kind: ClickKind) -> bool {
        if self.device.is_none() {
            self.try_build();
        }
        if self.device.is_none() {
            return false;
        }
        match kind {
            ClickKind::HoldDown => {
                if self.emit_key(button, 1) {
                    self.held = Some(button);
                    true
                } else {
                    false
                }
            }
            ClickKind::Release => {
                let ok = self.emit_key(button, 0);
                if ok && self.held == Some(button) {
                    self.held = None;
                }
                ok
            }
            _ => {
                for i in 0..kind.presses() {
                    if !self.emit_key(button, 1) {
                        return false;
                    }
                    std::thread::sleep(Duration::from_millis(12));
                    if !self.emit_key(button, 0) {
                        return false;
                    }
                    if i + 1 < kind.presses() {
                        std::thread::sleep(Duration::from_millis(30));
                    }
                }
                true
            }
        }
    }

    fn is_available(&mut self) -> bool {
        if self.device.is_none() {
            self.try_build();
        }
        self.device.is_some()
    }

    fn name(&self) -> &'static str {
        "uinput"
    }
}

impl Drop for UInputBackend {
    fn drop(&mut self) {
        if let Some(b) = self.held.take() {
            let _ = self.emit_key(b, 0);
        }
    }
}

fn run_tool(prog: &PathBuf, args: &[&str]) -> bool {
    Command::new(prog)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub struct YdotoolBackend {
    prog: PathBuf,
}

impl YdotoolBackend {
    fn flag(button: Button) -> &'static str {
        match button {
            Button::Left => "0xC0",
            Button::Right => "0xC1",
            Button::Middle => "0xC2",
        }
    }
}

impl MouseBackend for YdotoolBackend {
    fn click(&mut self, button: Button, kind: ClickKind) -> bool {
        let flag = Self::flag(button);
        match kind {
            ClickKind::HoldDown => run_tool(&self.prog, &["mousedown", flag]),
            ClickKind::Release => run_tool(&self.prog, &["mouseup", flag]),
            _ => {
                for _ in 0..kind.presses() {
                    if !run_tool(&self.prog, &["click", flag]) {
                        return false;
                    }
                }
                true
            }
        }
    }
    fn is_available(&mut self) -> bool {
        true
    }
    fn name(&self) -> &'static str {
        "ydotool"
    }
}

pub struct XdotoolBackend {
    prog: PathBuf,
}

impl XdotoolBackend {
    fn num(button: Button) -> &'static str {
        match button {
            Button::Left => "1",
            Button::Middle => "2",
            Button::Right => "3",
        }
    }
}

impl MouseBackend for XdotoolBackend {
    fn click(&mut self, button: Button, kind: ClickKind) -> bool {
        let num = Self::num(button);
        match kind {
            ClickKind::HoldDown => run_tool(&self.prog, &["mousedown", num]),
            ClickKind::Release => run_tool(&self.prog, &["mouseup", num]),
            _ => {
                for _ in 0..kind.presses() {
                    if !run_tool(&self.prog, &["click", num]) {
                        return false;
                    }
                }
                true
            }
        }
    }
    fn is_available(&mut self) -> bool {
        true
    }
    fn name(&self) -> &'static str {
        "xdotool"
    }
}

pub struct NullBackend;

impl MouseBackend for NullBackend {
    fn click(&mut self, _button: Button, _kind: ClickKind) -> bool {
        false
    }
    fn is_available(&mut self) -> bool {
        false
    }
    fn name(&self) -> &'static str {
        "none"
    }
}

/// Open the best available backend: uinput first, then ydotool, then
/// xdotool. Returns the backend plus the uinput permission state so the
/// GUI banner and error messages match the Python app.
pub fn open_backend() -> (Box<dyn MouseBackend>, bool) {
    let writable = UInputBackend::is_uinput_writable();
    let mut uinput = UInputBackend::new();
    if uinput.is_available() {
        return (Box::new(uinput), true);
    }
    let ydotool = resolve_program("ydotool");
    if which_exists(&ydotool) {
        return (Box::new(YdotoolBackend { prog: ydotool }), writable);
    }
    let xdotool = resolve_program("xdotool");
    if which_exists(&xdotool) {
        return (Box::new(XdotoolBackend { prog: xdotool }), writable);
    }
    (Box::new(NullBackend), writable)
}

fn which_exists(p: &PathBuf) -> bool {
    use std::os::unix::fs::PermissionsExt;
    match std::fs::metadata(p) {
        Ok(m) => m.is_file() && m.permissions().mode() & 0o111 != 0,
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn click_kind_presses_match_python() {
        assert_eq!(ClickKind::Single.presses(), 1);
        assert_eq!(ClickKind::Double.presses(), 2);
        assert_eq!(ClickKind::Triple.presses(), 3);
        assert_eq!(YdotoolBackend::flag(Button::Left), "0xC0");
        assert_eq!(YdotoolBackend::flag(Button::Right), "0xC1");
        assert_eq!(YdotoolBackend::flag(Button::Middle), "0xC2");
        assert_eq!(XdotoolBackend::num(Button::Left), "1");
        assert_eq!(XdotoolBackend::num(Button::Middle), "2");
        assert_eq!(XdotoolBackend::num(Button::Right), "3");
    }

    #[test]
    fn null_backend_unavailable() {
        let mut b = NullBackend;
        assert!(!b.is_available());
        assert!(!b.click(Button::Left, ClickKind::Single));
    }
}
