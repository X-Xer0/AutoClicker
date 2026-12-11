use crate::hyprland::resolve_program;
use std::process::{Command, Stdio};

/// Send a desktop notification via notify-send if available.
pub fn notify_desktop(summary: &str, message: &str) {
    let prog = resolve_program("notify-send");
    let _ = Command::new(prog)
        .args(["-a", "AutoClicker", "-i", "input-mouse", summary, message])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}
