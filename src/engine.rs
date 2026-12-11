use crate::config::{Config, LocMode, WorkspaceTarget};
use crate::hyprland::{start_workspace_watcher, HyprlandClient};
use crate::mouse::{open_backend, ClickKind, MouseBackend};
use crate::notify::notify_desktop;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::time::{Duration, Instant};

pub type StatusCallback = Arc<dyn Fn(bool, String) + Send + Sync>;

#[derive(Default)]
struct EngineState {
    running: bool,
    paused: bool,
    clicks: u64,
}

struct Inner {
    config: RwLock<Config>,
    state: Mutex<EngineState>,
    cond: Condvar,
    hypr: Arc<HyprlandClient>,
    backend: Mutex<Box<dyn MouseBackend>>,
    on_status: StatusCallback,
    held: Mutex<Option<crate::config::Button>>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    ws_rx: Mutex<Option<(Receiver<i32>, Arc<AtomicBool>)>>,
}

pub struct AutoClickerEngine {
    inner: Arc<Inner>,
    /// Whether /dev/uinput was writable when the backend opened.
    pub uinput_writable: bool,
}

impl AutoClickerEngine {
    pub fn new(hypr: Arc<HyprlandClient>, on_status: StatusCallback) -> AutoClickerEngine {
        let (backend, writable) = open_backend();
        AutoClickerEngine {
            inner: Arc::new(Inner {
                config: RwLock::new(Config::default()),
                state: Mutex::new(EngineState::default()),
                cond: Condvar::new(),
                hypr,
                backend: Mutex::new(backend),
                on_status,
                held: Mutex::new(None),
                thread: Mutex::new(None),
                ws_rx: Mutex::new(None),
            }),
            uinput_writable: writable,
        }
    }

    /// Construct with a specific backend (tests, fake backends).
    #[allow(dead_code)]
    pub fn with_backend(
        hypr: Arc<HyprlandClient>,
        on_status: StatusCallback,
        backend: Box<dyn MouseBackend>,
        uinput_writable: bool,
    ) -> AutoClickerEngine {
        AutoClickerEngine {
            inner: Arc::new(Inner {
                config: RwLock::new(Config::default()),
                state: Mutex::new(EngineState::default()),
                cond: Condvar::new(),
                hypr,
                backend: Mutex::new(backend),
                on_status,
                held: Mutex::new(None),
                thread: Mutex::new(None),
                ws_rx: Mutex::new(None),
            }),
            uinput_writable,
        }
    }

    pub fn get_config(&self) -> Config {
        self.inner.config.read().unwrap().clone()
    }

    pub fn set_config(&self, cfg: Config) {
        *self.inner.config.write().unwrap() = cfg;
        self.inner.cond.notify_all();
    }

    pub fn is_running(&self) -> bool {
        self.inner.state.lock().unwrap().running
    }

    pub fn clicks_performed(&self) -> u64 {
        self.inner.state.lock().unwrap().clicks
    }

    #[allow(dead_code)] // parity with the Python engine.paused field
    pub fn set_paused(&self, paused: bool) {
        self.inner.state.lock().unwrap().paused = paused;
        self.inner.cond.notify_all();
    }

    fn callback(&self, running: bool, msg: String) {
        (self.inner.on_status)(running, msg);
    }

    fn release_held(inner: &Inner) {
        let held = inner.held.lock().unwrap().take();
        if let Some(button) = held {
            if let Ok(mut backend) = inner.backend.lock() {
                let _ = backend.click(button, ClickKind::Release);
            }
        }
    }

    pub fn start(&self) -> Result<(), String> {
        {
            let st = self.inner.state.lock().unwrap();
            if st.running {
                return Ok(());
            }
        }
        let available = {
            let mut backend = self.inner.backend.lock().unwrap();
            backend.is_available()
        };
        if !available {
            let msg = "ERR: Missing /dev/uinput permission".to_string();
            {
                let mut st = self.inner.state.lock().unwrap();
                st.running = false;
            }
            self.callback(false, msg.clone());
            notify_desktop(
                "AutoClicker Error",
                "Permission denied on /dev/uinput! Run setup script.",
            );
            return Err(msg);
        }
        // Fresh workspace watcher for this run; stop the previous one.
        {
            let mut slot = self.inner.ws_rx.lock().unwrap();
            if let Some((_, flag)) = slot.take() {
                flag.store(true, Ordering::SeqCst);
            }
            let (rx, flag) = start_workspace_watcher(Arc::clone(&self.inner.hypr));
            *slot = Some((rx, flag));
        }
        {
            let mut st = self.inner.state.lock().unwrap();
            st.running = true;
            st.paused = false;
            st.clicks = 0;
        }
        let inner = Arc::clone(&self.inner);
        let handle = std::thread::Builder::new()
            .name("hypr-autoclicker-engine".into())
            .spawn(move || run_loop(&inner))
            .map_err(|e| format!("could not spawn click thread: {e}"))?;
        *self.inner.thread.lock().unwrap() = Some(handle);
        self.callback(true, "Running".to_string());
        Ok(())
    }

    pub fn stop(&self) -> bool {
        let was_running = {
            let mut st = self.inner.state.lock().unwrap();
            let was = st.running;
            st.running = false;
            st.paused = false;
            was
        };
        if !was_running {
            return false;
        }
        self.inner.cond.notify_all();
        if let Some(h) = self.inner.thread.lock().unwrap().take() {
            let _ = h.join();
        }
        // The loop releases a held button on exit; belt and braces here in
        // case the thread already finished via completion.
        Self::release_held(&self.inner);
        self.callback(false, "Stopped".to_string());
        true
    }

    /// Toggle start/stop. Returns the running state after the operation.
    pub fn toggle(&self) -> Result<bool, String> {
        if self.is_running() {
            self.stop();
            Ok(false)
        } else {
            self.start()?;
            Ok(self.is_running())
        }
    }
}

fn notify(inner: &Inner, running: bool, msg: String) {
    (inner.on_status)(running, msg);
}

fn is_running(inner: &Inner) -> bool {
    inner.state.lock().unwrap().running
}

/// Wait until `deadline` or until running becomes false. Parks on the
/// condvar in segments of at most 100 ms, then spins only the final
/// sub-millisecond for precision. Returns false if stopped.
fn wait_until(inner: &Inner, deadline: Instant) -> bool {
    let mut guard = inner.state.lock().unwrap();
    loop {
        if !guard.running {
            return false;
        }
        let now = Instant::now();
        if now >= deadline {
            return true;
        }
        let remaining = deadline - now;
        if remaining > Duration::from_millis(1) {
            let seg = remaining
                .saturating_sub(Duration::from_millis(1))
                .min(Duration::from_millis(100));
            let (g, _timeout) = inner.cond.wait_timeout(guard, seg).unwrap();
            guard = g;
        } else {
            drop(guard);
            while Instant::now() < deadline {
                std::hint::spin_loop();
            }
            guard = inner.state.lock().unwrap();
            if !guard.running {
                return false;
            }
            return true;
        }
    }
}

/// Interruptible plain sleep in 50 ms segments. False if stopped.
fn sleep_interruptible(inner: &Inner, dur: Duration) -> bool {
    let deadline = Instant::now() + dur;
    let mut guard = inner.state.lock().unwrap();
    loop {
        if !guard.running {
            return false;
        }
        let now = Instant::now();
        if now >= deadline {
            return true;
        }
        let seg = (deadline - now).min(Duration::from_millis(50));
        let (g, _) = inner.cond.wait_timeout(guard, seg).unwrap();
        guard = g;
    }
}

fn run_loop(inner: &Inner) {
    // 1. Start delay countdown (interruptible by stop).
    let delay = inner.config.read().unwrap().start_delay;
    if delay > Duration::ZERO && !sleep_interruptible(inner, delay) {
        return;
    }

    let mut next = Instant::now();
    let mut ws_paused = false;
    let mut cached_ws: Option<i32> = None;

    'outer: loop {
        if !is_running(inner) {
            break;
        }
        let cfg = inner.config.read().unwrap().clone();

        if inner.state.lock().unwrap().paused {
            if !sleep_interruptible(inner, Duration::from_millis(50)) {
                break;
            }
            next = Instant::now();
            continue;
        }

        // Drain workspace events so the cache is used, never a per-click query.
        {
            let rx_guard = inner.ws_rx.lock().unwrap();
            if let Some((rx, _stop)) = rx_guard.as_ref() {
                while let Ok(id) = rx.try_recv() {
                    cached_ws = Some(id);
                }
            }
        }

        // Workspace guard.
        if let WorkspaceTarget::Id(target) = cfg.target_workspace {
            if cached_ws.is_none() {
                cached_ws = inner.hypr.get_active_workspace();
            }
            match cached_ws {
                Some(active) if active != target => {
                    if !ws_paused {
                        ws_paused = true;
                        // Never leave a button held while paused elsewhere.
                        AutoClickerEngine::release_held(inner);
                        notify(inner, true, format!("Paused (On Ws {active})"));
                    }
                    if !sleep_interruptible(inner, Duration::from_millis(80)) {
                        break 'outer;
                    }
                    next = Instant::now();
                    continue 'outer;
                }
                _ => {
                    if ws_paused {
                        ws_paused = false;
                        notify(inner, true, "Running".to_string());
                    }
                }
            }
        } else if ws_paused {
            ws_paused = false;
            notify(inner, true, "Running".to_string());
        }

        if cfg.location_mode == LocMode::Fixed {
            inner.hypr.move_to(cfg.fixed_x, cfg.fixed_y);
        }

        let success = {
            let mut backend = inner.backend.lock().unwrap();
            backend.click(cfg.button, cfg.click_type.into())
        };
        if success {
            let mut st = inner.state.lock().unwrap();
            st.clicks += 1;
            if cfg.click_type == crate::config::ClickType::HoldDown {
                drop(st);
                *inner.held.lock().unwrap() = Some(cfg.button);
            }
        } else if !sleep_interruptible(inner, Duration::from_millis(500)) {
            break;
        }

        // Target count reached? (Counts click actions, like Python.)
        let (done, clicks) = {
            let st = inner.state.lock().unwrap();
            (
                cfg.target_clicks > 0 && st.clicks >= cfg.target_clicks,
                st.clicks,
            )
        };
        if done {
            AutoClickerEngine::release_held(inner);
            {
                let mut st = inner.state.lock().unwrap();
                st.running = false;
            }
            notify(inner, false, format!("Completed ({clicks} clicks)"));
            break;
        }

        // Deadline scheduling. If we are behind, restart from now instead
        // of bursting to catch up.
        next += cfg.interval;
        let now = Instant::now();
        if next <= now {
            next = now;
        }
        if !wait_until(inner, next) {
            break;
        }
    }

    AutoClickerEngine::release_held(inner);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Button, ClickType};
    use crate::mouse::{ClickKind, MouseBackend};
    use std::sync::Mutex as StdMutex;

    type FakeLog = Arc<StdMutex<Vec<(Button, ClickKind)>>>;

    fn test_engine(fail: bool) -> (AutoClickerEngine, FakeLog) {
        struct SharedFake {
            log: FakeLog,
            fail: bool,
        }
        impl MouseBackend for SharedFake {
            fn click(&mut self, button: Button, kind: ClickKind) -> bool {
                self.log.lock().unwrap().push((button, kind));
                !self.fail
            }
            fn is_available(&mut self) -> bool {
                true
            }
            fn name(&self) -> &'static str {
                "fake"
            }
        }
        let log = Arc::new(StdMutex::new(Vec::new()));
        let hypr = Arc::new(HyprlandClient::new());
        let engine = AutoClickerEngine::with_backend(
            hypr,
            Arc::new(|_, _| {}),
            Box::new(SharedFake {
                log: Arc::clone(&log),
                fail,
            }),
            true,
        );
        (engine, log)
    }

    fn fast_cfg(clicks: u64) -> Config {
        Config {
            interval: Duration::from_millis(5),
            target_clicks: clicks,
            ..Config::default()
        }
    }

    #[test]
    fn finite_count_completes_exactly() {
        let (engine, log) = test_engine(false);
        engine.set_config(fast_cfg(10));
        engine.start().unwrap();
        // Wait for the loop thread to finish on its own.
        let deadline = Instant::now() + Duration::from_secs(5);
        while engine.is_running() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!engine.is_running());
        assert_eq!(engine.clicks_performed(), 10);
        assert_eq!(log.lock().unwrap().len(), 10);
        engine.stop();
    }

    #[test]
    fn hold_is_released_on_stop() {
        let (engine, log) = test_engine(false);
        let mut cfg = fast_cfg(0);
        cfg.click_type = ClickType::HoldDown;
        engine.set_config(cfg);
        engine.start().unwrap();
        std::thread::sleep(Duration::from_millis(60));
        engine.stop();
        let events = log.lock().unwrap();
        assert!(
            events.iter().any(|(_, k)| *k == ClickKind::HoldDown),
            "expected a hold_down event"
        );
        assert!(
            events.iter().any(|(_, k)| *k == ClickKind::Release),
            "expected a release event after stop, got {events:?}"
        );
    }

    #[test]
    fn double_counts_as_one_action() {
        let (engine, log) = test_engine(false);
        let mut cfg = fast_cfg(3);
        cfg.click_type = ClickType::Double;
        engine.set_config(cfg);
        engine.start().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while engine.is_running() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(engine.clicks_performed(), 3);
        assert_eq!(
            log.lock()
                .unwrap()
                .iter()
                .filter(|(_, k)| *k == ClickKind::Double)
                .count(),
            3
        );
        engine.stop();
    }
}
