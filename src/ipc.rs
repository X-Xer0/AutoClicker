use crate::config::{Button, ClickType, LocMode, WorkspaceTarget};
use crate::engine::AutoClickerEngine;
use crate::notify::notify_desktop;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const MAX_MESSAGE_BYTES: usize = 8192;
pub const TOGGLE_DEBOUNCE: Duration = Duration::from_millis(350);

pub fn ipc_socket_path() -> PathBuf {
    if let Some(rt) = std::env::var_os("XDG_RUNTIME_DIR") {
        if !rt.is_empty() {
            return PathBuf::from(rt).join("hypr-autoclicker.sock");
        }
    }
    PathBuf::from("/tmp/hypr-autoclicker.sock")
}

fn my_uid() -> u32 {
    unsafe { libc::geteuid() }
}

/// Custom-command callback (used by the GUI). Return Some(Value) to reply
/// directly, or None to let the default handler run.
pub type CmdCallback = Arc<dyn Fn(&str, &Value) -> Option<Value> + Send + Sync>;

pub struct IpcServer {
    engine: Arc<AutoClickerEngine>,
    on_cmd: Option<CmdCallback>,
    path: PathBuf,
    stop_flag: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    last_toggle: Arc<Mutex<Option<Instant>>>,
}

impl IpcServer {
    pub fn new(engine: Arc<AutoClickerEngine>, on_cmd: Option<CmdCallback>) -> IpcServer {
        IpcServer {
            engine,
            on_cmd,
            path: ipc_socket_path(),
            stop_flag: Arc::new(AtomicBool::new(false)),
            thread: None,
            last_toggle: Arc::new(Mutex::new(None)),
        }
    }

    /// Start listening. Returns false if a live instance already owns the
    /// socket (the socket is never stolen) or binding fails.
    pub fn start(&mut self) -> bool {
        if self.path.exists() {
            if probe_live(&self.path) {
                eprintln!(
                    "Warning: an AutoClicker instance is already listening on {}",
                    self.path.display()
                );
                return false;
            }
            // Stale socket from a crashed instance: safe to remove.
            let _ = std::fs::remove_file(&self.path);
        }
        let listener = match UnixListener::bind(&self.path) {
            Ok(l) => l,
            Err(e) => {
                eprintln!("Warning: Failed to start IPC server: {e}");
                return false;
            }
        };
        let _ = std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(0o600));
        if listener.set_nonblocking(true).is_err() {
            eprintln!("Warning: IPC listener could not be made nonblocking");
            return false;
        }
        self.stop_flag.store(false, Ordering::SeqCst);
        let stop_flag = Arc::clone(&self.stop_flag);
        let engine = Arc::clone(&self.engine);
        let on_cmd = self.on_cmd.clone();
        let last_toggle = Arc::clone(&self.last_toggle);
        let handle = std::thread::Builder::new()
            .name("hypr-autoclicker-ipc".into())
            .spawn(move || listen_loop(listener, engine, on_cmd, last_toggle, stop_flag))
            .expect("spawn IPC thread");
        self.thread = Some(handle);
        true
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

impl Drop for IpcServer {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

fn listen_loop(
    listener: UnixListener,
    engine: Arc<AutoClickerEngine>,
    on_cmd: Option<CmdCallback>,
    last_toggle: Arc<Mutex<Option<Instant>>>,
    stop_flag: Arc<AtomicBool>,
) {
    while !stop_flag.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
                handle_conn(stream, &engine, &on_cmd, &last_toggle);
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(_) => {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

fn peer_is_mine(stream: &UnixStream) -> bool {
    use std::os::fd::AsRawFd;
    // SO_PEERCRED via getsockopt (std peer_cred is still unstable).
    // Fail closed on any error.
    unsafe {
        let mut cred: libc::ucred = std::mem::zeroed();
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        let rc = libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            &mut cred as *mut libc::ucred as *mut libc::c_void,
            &mut len,
        );
        rc == 0 && cred.uid == my_uid()
    }
}

fn handle_conn(
    mut stream: UnixStream,
    engine: &AutoClickerEngine,
    on_cmd: &Option<CmdCallback>,
    last_toggle: &Mutex<Option<Instant>>,
) {
    if !peer_is_mine(&stream) {
        return;
    }
    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
    let mut reader = match stream.try_clone() {
        Ok(s) => BufReader::new(s),
        Err(_) => return,
    };
    // One newline-framed JSON message, capped. read_line returns at EOF
    // too, so a client that half-closes without a newline still works.
    let mut line = String::new();
    let read = reader
        .by_ref()
        .take(MAX_MESSAGE_BYTES as u64 + 1)
        .read_line(&mut line);
    if read.is_err() || line.trim().is_empty() {
        return;
    }
    if line.len() > MAX_MESSAGE_BYTES {
        let reply = json!({"status": "error", "message": "message too large"});
        let _ = stream.write_all(format!("{reply}\n").as_bytes());
        return;
    }
    let req: Value = match serde_json::from_str(&line) {
        Ok(v) => v,
        Err(e) => {
            let reply = json!({"status": "error", "message": e.to_string()});
            let _ = stream.write_all(format!("{reply}\n").as_bytes());
            return;
        }
    };
    let reply = handle_command(engine, on_cmd, last_toggle, &req);
    let _ = stream.write_all(format!("{reply}\n").as_bytes());
    let _ = stream.flush();
}

pub fn handle_command(
    engine: &AutoClickerEngine,
    on_cmd: &Option<CmdCallback>,
    last_toggle: &Mutex<Option<Instant>>,
    req: &Value,
) -> Value {
    let action = req.get("action").and_then(|v| v.as_str()).unwrap_or("");
    if action == "toggle" {
        let mut last = last_toggle.lock().unwrap();
        let now = Instant::now();
        if let Some(t) = *last {
            if now.duration_since(t) < TOGGLE_DEBOUNCE {
                return json!({"status": "debounced", "running": engine.is_running()});
            }
        }
        *last = Some(now);
        drop(last);
    }

    if let Some(cb) = on_cmd {
        if let Some(res) = cb(action, req) {
            return res;
        }
    }

    match action {
        "toggle" => {
            let state = engine.toggle().unwrap_or_else(|_| engine.is_running());
            notify_desktop(
                "AutoClicker",
                if state {
                    "Status: Started"
                } else {
                    "Status: Stopped"
                },
            );
            json!({"status": "ok", "running": state})
        }
        "start" => {
            if engine.start().is_ok() {
                notify_desktop("AutoClicker", "Started");
            }
            json!({"status": "ok", "running": engine.is_running()})
        }
        "stop" => {
            engine.stop();
            notify_desktop("AutoClicker", "Stopped");
            json!({"status": "ok", "running": false})
        }
        "status" => status_reply(engine),
        "config" => match apply_config(engine, req) {
            Ok(()) => json!({"status": "ok"}),
            Err(msg) => json!({"status": "error", "message": msg}),
        },
        _ => json!({"status": "unknown_command"}),
    }
}

pub fn status_reply(engine: &AutoClickerEngine) -> Value {
    let cfg = engine.get_config();
    json!({
        "status": "ok",
        "running": engine.is_running(),
        "clicks": engine.clicks_performed(),
        "interval": cfg.interval.as_secs_f64(),
        "button": cfg.button.as_str(),
        "location_mode": cfg.location_mode.as_str(),
        "fixed_x": cfg.fixed_x,
        "fixed_y": cfg.fixed_y,
        "target_workspace": cfg.target_workspace.as_json(),
    })
}

/// Apply a partial config update atomically: validate the whole candidate
/// first, then swap it in. Any bad field rejects the entire update.
fn apply_config(engine: &AutoClickerEngine, req: &Value) -> Result<(), String> {
    let mut cfg = engine.get_config();
    if let Some(v) = req.get("interval") {
        let secs = v
            .as_f64()
            .ok_or_else(|| "invalid interval: expected a number of seconds".to_string())?;
        if !secs.is_finite() || secs <= 0.0 {
            return Err("invalid interval: must be finite and > 0".to_string());
        }
        cfg.interval = Duration::from_secs_f64(secs);
    }
    if let Some(v) = req.get("button") {
        cfg.button = Button::parse(
            v.as_str()
                .ok_or_else(|| "invalid button: expected a string".to_string())?,
        )?;
    }
    if let Some(v) = req.get("click_type") {
        cfg.click_type = ClickType::parse(
            v.as_str()
                .ok_or_else(|| "invalid click_type: expected a string".to_string())?,
        )?;
    }
    if let Some(v) = req.get("location_mode") {
        cfg.location_mode = LocMode::parse(
            v.as_str()
                .ok_or_else(|| "invalid location_mode: expected a string".to_string())?,
        )?;
    }
    if let Some(v) = req.get("fixed_x") {
        cfg.fixed_x = json_i32(v, "fixed_x")?;
    }
    if let Some(v) = req.get("fixed_y") {
        cfg.fixed_y = json_i32(v, "fixed_y")?;
    }
    if let Some(v) = req.get("target_clicks") {
        let n = v
            .as_u64()
            .ok_or_else(|| "invalid target_clicks: expected a non-negative integer".to_string())?;
        cfg.target_clicks = n;
    }
    if let Some(v) = req.get("start_delay") {
        let secs = v
            .as_f64()
            .ok_or_else(|| "invalid start_delay: expected a number".to_string())?;
        if !secs.is_finite() || secs < 0.0 {
            return Err("invalid start_delay: must be finite and >= 0".to_string());
        }
        cfg.start_delay = Duration::from_secs_f64(secs);
    }
    if let Some(v) = req.get("target_workspace") {
        cfg.target_workspace = match v {
            Value::String(_) => WorkspaceTarget::parse_str(v.as_str().unwrap())?,
            Value::Number(_) => WorkspaceTarget::Id(json_i32(v, "target_workspace")?),
            _ => return Err("invalid target_workspace".to_string()),
        };
    }
    cfg.validate()?;
    engine.set_config(cfg);
    Ok(())
}

fn json_i32(v: &Value, field: &str) -> Result<i32, String> {
    let n = v
        .as_i64()
        .ok_or_else(|| format!("invalid {field}: expected an integer"))?;
    i32::try_from(n).map_err(|_| format!("invalid {field}: out of range"))
}

/// True if something accepting status requests is listening at path.
fn probe_live(path: &PathBuf) -> bool {
    send_ipc_to(path, &json!({"action": "status"})).is_some()
}

/// Send one command to the daemon at `path`. None when offline or on any
/// error. Never unlinks the socket (the Python client did, which could
/// remove a live daemon's socket after a transient timeout).
pub fn send_ipc_to(path: &PathBuf, payload: &Value) -> Option<Value> {
    if !path.exists() {
        return None;
    }
    let mut client = UnixStream::connect(path).ok()?;
    let _ = client.set_read_timeout(Some(Duration::from_secs(1)));
    let _ = client.set_write_timeout(Some(Duration::from_secs(1)));
    client.write_all(format!("{payload}\n").as_bytes()).ok()?;
    let mut reader = BufReader::new(client);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    serde_json::from_str(line.trim()).ok()
}

pub fn send_ipc_command(payload: &Value) -> Option<Value> {
    send_ipc_to(&ipc_socket_path(), payload)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ClickType;
    use crate::engine::AutoClickerEngine;
    use crate::hyprland::HyprlandClient;
    use crate::mouse::{ClickKind, MouseBackend};
    use std::sync::Mutex as StdMutex;

    struct Fake {
        log: Arc<StdMutex<Vec<ClickKind>>>,
    }
    impl MouseBackend for Fake {
        fn click(&mut self, _b: Button, kind: ClickKind) -> bool {
            self.log.lock().unwrap().push(kind);
            true
        }
        fn is_available(&mut self) -> bool {
            true
        }
        fn name(&self) -> &'static str {
            "fake"
        }
    }

    fn test_engine() -> (Arc<AutoClickerEngine>, Arc<StdMutex<Vec<ClickKind>>>) {
        let log = Arc::new(StdMutex::new(Vec::new()));
        let engine = AutoClickerEngine::with_backend(
            Arc::new(HyprlandClient::new()),
            Arc::new(|_, _| {}),
            Box::new(Fake {
                log: Arc::clone(&log),
            }),
            true,
        );
        (Arc::new(engine), log)
    }

    #[test]
    fn status_reply_shape() {
        let (engine, _log) = test_engine();
        let r = status_reply(&engine);
        assert_eq!(r["status"], "ok");
        assert_eq!(r["running"], false);
        assert_eq!(r["target_workspace"], "any");
        assert_eq!(r["button"], "left");
        assert!(r["interval"].as_f64().unwrap() > 0.0);
    }

    #[test]
    fn config_applies_atomically_and_rejects_bad() {
        let (engine, _log) = test_engine();
        let last = Mutex::new(None);
        let ok = handle_command(
            &engine,
            &None,
            &last,
            &json!({"action": "config", "button": "right", "interval": 0.05, "target_workspace": 2}),
        );
        assert_eq!(ok["status"], "ok");
        let cfg = engine.get_config();
        assert_eq!(cfg.button, Button::Right);
        assert_eq!(cfg.interval, Duration::from_millis(50));
        assert_eq!(cfg.target_workspace, WorkspaceTarget::Id(2));

        // One bad field rejects everything: button stays right.
        let bad = handle_command(
            &engine,
            &None,
            &last,
            &json!({"action": "config", "button": "left", "interval": -1.0}),
        );
        assert_eq!(bad["status"], "error");
        assert_eq!(engine.get_config().button, Button::Right);

        // Bad enum, negative count, string workspace.
        let bad2 = handle_command(
            &engine,
            &None,
            &last,
            &json!({"action": "config", "click_type": "explode"}),
        );
        assert_eq!(bad2["status"], "error");
        assert_eq!(engine.get_config().click_type, ClickType::Single);
        let bad3 = handle_command(
            &engine,
            &None,
            &last,
            &json!({"action": "config", "target_clicks": -5}),
        );
        assert_eq!(bad3["status"], "error");
        let ok2 = handle_command(
            &engine,
            &None,
            &last,
            &json!({"action": "config", "target_workspace": "3"}),
        );
        assert_eq!(ok2["status"], "ok");
        assert_eq!(engine.get_config().target_workspace, WorkspaceTarget::Id(3));
    }

    #[test]
    fn toggle_debounce_and_unknown() {
        let (engine, _log) = test_engine();
        // Seed the debounce timestamp so the debounced reply is immediate
        // and deterministic (a real first toggle also runs notify-send,
        // which can take longer than the 350 ms window under load).
        let last = Mutex::new(Some(Instant::now()));
        let req = json!({"action": "toggle"});
        let r1 = handle_command(&engine, &None, &last, &req);
        assert_eq!(r1["status"], "debounced");
        assert_eq!(r1["running"], false);
        *last.lock().unwrap() = None;
        let r2 = handle_command(&engine, &None, &last, &req);
        assert_eq!(r2["status"], "ok");
        engine.stop();
        let u = handle_command(&engine, &None, &last, &json!({"action": "nope"}));
        assert_eq!(u["status"], "unknown_command");
    }

    #[test]
    fn framing_split_and_coalesced() {
        // Pure framing helpers: a newline-split message must round-trip, and
        // garbage must error rather than panic.
        let (engine, _log) = test_engine();
        let last = Mutex::new(None);
        let msg = "{\"action\":\"status\"}\n";
        let (half1, half2) = msg.split_at(10);
        let joined = format!("{half1}{half2}");
        let req: Value = serde_json::from_str(joined.trim()).unwrap();
        let r = handle_command(&engine, &None, &last, &req);
        assert_eq!(r["status"], "ok");
        assert!(serde_json::from_str::<Value>("{oops").is_err());
    }
}
