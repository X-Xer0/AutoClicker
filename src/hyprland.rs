use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Resolve a program name to an absolute path via PATH, once at startup.
/// Falls back to the bare name so Command still searches PATH.
pub fn resolve_program(name: &str) -> PathBuf {
    if name.contains('/') {
        return PathBuf::from(name);
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let candidate = dir.join(name);
            if is_executable(&candidate) {
                return candidate;
            }
        }
    }
    PathBuf::from(name)
}

fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    match std::fs::metadata(p) {
        Ok(m) => m.is_file() && m.permissions().mode() & 0o111 != 0,
        Err(_) => false,
    }
}

fn hypr_socket_dir() -> Option<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    let sig = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    if runtime.is_empty() || sig.is_empty() {
        return None;
    }
    let dir = PathBuf::from(runtime).join("hypr").join(sig);
    if dir.is_dir() {
        Some(dir)
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MoveForm {
    EvalLua,
    Dispatch,
}

/// What a socket2 workspace-ish event tells us.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceEvent {
    Id(i32),
    /// Workspace changed, but the payload is a name: caller should re-query.
    Changed,
}

/// Parse a socket2 event line like `workspace>>2` or `workspacev2>>2;..`.
pub fn parse_workspace_event(line: &str) -> Option<WorkspaceEvent> {
    let (name, data) = line.trim().split_once(">>")?;
    match name {
        "workspacev2" => {
            let first = data.split(';').next()?.trim();
            first.parse::<i32>().ok().map(WorkspaceEvent::Id)
        }
        "workspace" => {
            let data = data.trim();
            match data.parse::<i32>() {
                Ok(id) => Some(WorkspaceEvent::Id(id)),
                Err(_) => Some(WorkspaceEvent::Changed),
            }
        }
        _ => None,
    }
}

/// Parse `hyprctl cursorpos` / socket reply like `822, 340`.
pub fn parse_cursorpos(text: &str) -> Option<(i32, i32)> {
    let (a, b) = text.trim().split_once(',')?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
}

/// Parse the text (non-JSON) `activeworkspace` socket reply.
/// First line looks like: `workspace 1 (1) on monitor eDP-1:`
pub fn parse_activeworkspace_text(text: &str) -> Option<i32> {
    let first = text.lines().next()?.trim();
    let open = first.rfind('(')?;
    let close = first[open..].find(')')? + open;
    first[open + 1..close].trim().parse().ok()
}

pub struct HyprlandClient {
    socket_path: Option<PathBuf>,
    socket2_path: Option<PathBuf>,
    hyprctl: Option<PathBuf>,
    slurp: Option<PathBuf>,
    move_form: Mutex<Option<MoveForm>>,
}

impl HyprlandClient {
    pub fn new() -> HyprlandClient {
        let dir = hypr_socket_dir();
        HyprlandClient {
            socket_path: dir.as_ref().map(|d| d.join(".socket.sock")),
            socket2_path: dir.map(|d| d.join(".socket2.sock")),
            hyprctl: program_if_found("hyprctl"),
            slurp: program_if_found("slurp"),
            move_form: Mutex::new(None),
        }
    }

    fn socket_command(&self, cmd: &str) -> Option<String> {
        let path = self.socket_path.as_ref()?;
        let mut stream = UnixStream::connect(path).ok()?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
        stream.write_all(cmd.as_bytes()).ok()?;
        let mut buf = String::new();
        // Replies are small; the socket may stay open briefly, so a read
        // timeout ends the read. Cap total size.
        let mut chunk = [0u8; 4096];
        loop {
            match stream.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    buf.push_str(&String::from_utf8_lossy(&chunk[..n]));
                    if buf.len() > 65536 {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        if buf.is_empty() {
            None
        } else {
            Some(buf)
        }
    }

    fn hyprctl_output(&self, args: &[&str]) -> Option<String> {
        let prog = self.hyprctl.as_ref()?;
        let out = Command::new(prog)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .ok()?;
        if out.status.success() {
            Some(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            None
        }
    }

    pub fn get_position(&self) -> Option<(i32, i32)> {
        if let Some(text) = self.socket_command("cursorpos") {
            if let Some(p) = parse_cursorpos(&text) {
                return Some(p);
            }
        }
        self.hyprctl_output(&["cursorpos"])
            .as_deref()
            .and_then(parse_cursorpos)
    }

    pub fn get_active_workspace(&self) -> Option<i32> {
        if let Some(text) = self.socket_command("activeworkspace") {
            if let Some(id) = parse_activeworkspace_text(&text) {
                return Some(id);
            }
        }
        let text = self.hyprctl_output(&["activeworkspace", "-j"])?;
        let v: serde_json::Value = serde_json::from_str(&text).ok()?;
        v.get("id")?.as_i64().map(|i| i as i32)
    }

    fn move_via_eval_socket(&self, x: i32, y: i32) -> bool {
        let cmd = format!("eval hl.dispatch(hl.dsp.cursor.move({{x={x}, y={y}}}))");
        match self.socket_command(&cmd) {
            Some(r) => r.trim_start().starts_with("ok"),
            None => false,
        }
    }

    fn move_via_dispatch_socket(&self, x: i32, y: i32) -> bool {
        let cmd = format!("dispatch movecursor {x} {y}");
        match self.socket_command(&cmd) {
            Some(r) => r.trim_start().starts_with("ok"),
            None => false,
        }
    }

    fn move_via_hyprctl_eval(&self, x: i32, y: i32) -> bool {
        let prog = match &self.hyprctl {
            Some(p) => p,
            None => return false,
        };
        let code = format!("hl.dispatch(hl.dsp.cursor.move({{x={x}, y={y}}}))");
        match Command::new(prog)
            .args(["eval", &code])
            .stdin(Stdio::null())
            .output()
        {
            Ok(out) => {
                String::from_utf8_lossy(&out.stdout)
                    .trim_start()
                    .starts_with("ok")
                    || String::from_utf8_lossy(&out.stderr)
                        .trim_start()
                        .starts_with("ok")
            }
            Err(_) => false,
        }
    }

    fn move_via_hyprctl_dispatch(&self, x: i32, y: i32) -> bool {
        let xs = x.to_string();
        let ys = y.to_string();
        self.hyprctl_output(&["dispatch", "movecursor", &xs, &ys])
            .is_some()
    }

    /// Move the cursor to exact screen coordinates. Tries the modern Lua
    /// eval form first (Hyprland >= 0.57, where classic dispatch syntax is
    /// broken), then the classic form. Caches the form that works.
    pub fn move_to(&self, x: i32, y: i32) {
        if let Some(form) = *self.move_form.lock().unwrap() {
            let ok = match form {
                MoveForm::EvalLua => {
                    self.move_via_eval_socket(x, y) || self.move_via_hyprctl_eval(x, y)
                }
                MoveForm::Dispatch => {
                    self.move_via_dispatch_socket(x, y) || self.move_via_hyprctl_dispatch(x, y)
                }
            };
            if ok {
                return;
            }
            // Cached form stopped working: fall through and re-probe.
            *self.move_form.lock().unwrap() = None;
        }
        if self.move_via_eval_socket(x, y) || self.move_via_hyprctl_eval(x, y) {
            *self.move_form.lock().unwrap() = Some(MoveForm::EvalLua);
            return;
        }
        if self.move_via_dispatch_socket(x, y) || self.move_via_hyprctl_dispatch(x, y) {
            *self.move_form.lock().unwrap() = Some(MoveForm::Dispatch);
        }
    }

    /// Use slurp to let the user pick a coordinate. None if cancelled.
    pub fn pick_coordinate(&self) -> Option<(i32, i32)> {
        let prog = self.slurp.as_ref()?;
        let out = Command::new(prog)
            .args(["-p", "-f", "%x,%y"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        parse_cursorpos(&text)
    }
}

fn program_if_found(name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        let p = PathBuf::from(name);
        return is_executable(&p).then_some(p);
    }
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|d| d.join(name))
            .find(|c| is_executable(c))
    })
}

/// Watch workspace changes on socket2. Sends the new workspace id on the
/// channel. Reconnects until the returned stop flag is set (std mpsc has
/// no is_closed, so shutdown is explicit).
pub fn start_workspace_watcher(
    client: Arc<HyprlandClient>,
) -> (std::sync::mpsc::Receiver<i32>, Arc<AtomicBool>) {
    let (tx, rx) = std::sync::mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = Arc::clone(&stop);
    std::thread::Builder::new()
        .name("hypr-autoclicker-ws-watch".into())
        .spawn(move || {
            while !stop_thread.load(Ordering::SeqCst) {
                if !watch_once(&client, &tx, &stop_thread) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        })
        .expect("spawn workspace watcher");
    (rx, stop)
}

/// Returns false when the watcher should exit (stop flag set).
fn watch_once(
    client: &HyprlandClient,
    tx: &std::sync::mpsc::Sender<i32>,
    stop: &AtomicBool,
) -> bool {
    let path = match &client.socket2_path {
        Some(p) => p.clone(),
        None => {
            // No Hyprland socket (non-Hyprland session): send nothing. The
            // engine falls back to querying the active workspace itself.
            while !stop.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(500));
            }
            return false;
        }
    };
    let stream = match UnixStream::connect(&path) {
        Ok(s) => s,
        Err(_) => return true,
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let mut reader = BufReader::new(File::from(std::os::fd::OwnedFd::from(stream)));
    loop {
        if stop.load(Ordering::SeqCst) {
            return false;
        }
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => return true, // server closed: reconnect
            Ok(_) => {}
            Err(_) => continue, // read timeout: re-check stop flag
        }
        match parse_workspace_event(&line) {
            Some(WorkspaceEvent::Id(id)) => {
                if tx.send(id).is_err() {
                    return false;
                }
            }
            Some(WorkspaceEvent::Changed) => {
                if let Some(id) = client.get_active_workspace() {
                    if tx.send(id).is_err() {
                        return false;
                    }
                }
            }
            None => {}
        }
    }
}

pub static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_sig: i32) {
    STOP_REQUESTED.store(true, Ordering::SeqCst);
}

/// Install SIGINT/SIGTERM handlers that set STOP_REQUESTED (async-signal-safe:
/// a single atomic store). Safe to call once at startup.
pub fn install_signal_handlers() {
    unsafe {
        let handler = on_signal as *const () as libc::sighandler_t;
        libc::signal(libc::SIGINT, handler);
        libc::signal(libc::SIGTERM, handler);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_cursorpos_cases() {
        assert_eq!(parse_cursorpos("822, 340"), Some((822, 340)));
        assert_eq!(parse_cursorpos("0,0\n"), Some((0, 0)));
        assert_eq!(parse_cursorpos("-5, 10"), Some((-5, 10)));
        assert_eq!(parse_cursorpos("junk"), None);
        assert_eq!(parse_cursorpos("1,2,3"), None);
        assert_eq!(parse_cursorpos(""), None);
    }

    #[test]
    fn parse_activeworkspace_text_cases() {
        assert_eq!(
            parse_activeworkspace_text("workspace 1 (1) on monitor eDP-1:\n\twindows: 1\n"),
            Some(1)
        );
        assert_eq!(
            parse_activeworkspace_text("workspace 10 (10) on monitor DP-1:"),
            Some(10)
        );
        assert_eq!(
            parse_activeworkspace_text("workspace special (-99) on monitor eDP-1:"),
            Some(-99)
        );
        assert_eq!(parse_activeworkspace_text("no parens here"), None);
    }

    #[test]
    fn workspace_event_cases() {
        assert_eq!(
            parse_workspace_event("workspace>>2\n"),
            Some(WorkspaceEvent::Id(2))
        );
        assert_eq!(
            parse_workspace_event("workspacev2>>3;web\n"),
            Some(WorkspaceEvent::Id(3))
        );
        assert_eq!(
            parse_workspace_event("workspace>>special:scratchpad\n"),
            Some(WorkspaceEvent::Changed)
        );
        assert_eq!(parse_workspace_event("windowtitle>>0x123\n"), None);
    }
}
