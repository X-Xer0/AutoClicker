mod config;
mod engine;
mod gui;
mod hyprland;
mod ipc;
mod mouse;
mod notify;

use clap::{Parser, ValueEnum};
use config::{parse_interval, parse_location, Button, ClickType, Config, LocMode, WorkspaceTarget};
use engine::AutoClickerEngine;
use hyprland::{HyprlandClient, STOP_REQUESTED};
use ipc::{send_ipc_command, IpcServer};
use notify::notify_desktop;
use serde_json::{json, Value};
use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum ButtonArg {
    Left,
    Right,
    Middle,
}

impl From<ButtonArg> for Button {
    fn from(b: ButtonArg) -> Button {
        match b {
            ButtonArg::Left => Button::Left,
            ButtonArg::Right => Button::Right,
            ButtonArg::Middle => Button::Middle,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum ClickTypeArg {
    Single,
    Double,
    Triple,
    #[value(name = "hold_down")]
    HoldDown,
}

impl From<ClickTypeArg> for ClickType {
    fn from(t: ClickTypeArg) -> ClickType {
        match t {
            ClickTypeArg::Single => ClickType::Single,
            ClickTypeArg::Double => ClickType::Double,
            ClickTypeArg::Triple => ClickType::Triple,
            ClickTypeArg::HoldDown => ClickType::HoldDown,
        }
    }
}

const EPILOG: &str = "Examples:
  hypr-autoclicker --toggle                       # Toggle start/stop via global shortcut
  hypr-autoclicker -i 50ms -b right               # Start 50ms interval right-clicker
  hypr-autoclicker -i 20Hz -l 960,540 -c 100       # Click 100 times at (960,540) at 20Hz
  hypr-autoclicker --pick                         # Visually pick screen coordinate with slurp
  hypr-autoclicker --coordinates                  # Live track cursor coordinates in terminal
  hypr-autoclicker --gui                          # Launch graphical interface";

#[derive(Parser, Debug)]
#[command(name = "hypr-autoclicker", version, about = "Hyprland Wayland Mouse Auto Clicker CLI", long_about = None, after_help = EPILOG)]
struct Args {
    /// Click interval (e.g. '100ms', '0.5s', '10Hz', '2m')
    #[arg(
        short = 'i',
        long = "interval",
        value_name = "INTERVAL",
        default_value = "100ms"
    )]
    interval: String,

    /// Mouse button to click
    #[arg(
        short = 'b',
        long = "button",
        value_name = "BUTTON",
        default_value = "left"
    )]
    button: ButtonArg,

    /// Click action type
    #[arg(
        short = 't',
        long = "click-type",
        value_name = "CLICK_TYPE",
        default_value = "single"
    )]
    click_type: ClickTypeArg,

    /// Location mode: 'current' or 'X,Y' coordinates (e.g. '960,540')
    #[arg(
        short = 'l',
        long = "location",
        value_name = "LOCATION",
        default_value = "current"
    )]
    location: String,

    /// Number of clicks to perform (0 for infinite)
    #[arg(short = 'c', long = "count", value_name = "COUNT", default_value_t = 0)]
    count: u64,

    /// Start delay countdown in seconds
    #[arg(
        short = 'd',
        long = "delay",
        value_name = "DELAY",
        default_value_t = 0.0
    )]
    delay: f64,

    /// Lock clicks to specific workspace ID (e.g. '1', '2', or 'any')
    #[arg(
        short = 'w',
        long = "workspace",
        value_name = "WORKSPACE",
        default_value = "any"
    )]
    workspace: String,

    /// Toggle start/stop on running instance, or open GUI
    #[arg(long = "toggle")]
    toggle: bool,

    /// Start auto clicker daemon
    #[arg(long = "start")]
    start: bool,

    /// Stop running auto clicker daemon
    #[arg(long = "stop")]
    stop: bool,

    /// Print running daemon status
    #[arg(long = "status")]
    status: bool,

    /// Interactively select screen coordinate using slurp
    #[arg(long = "pick")]
    pick: bool,

    /// Live display mouse cursor position in terminal
    #[arg(long = "coordinates")]
    coordinates: bool,

    /// Launch Graphical Interface (GUI)
    #[arg(long = "gui")]
    gui: bool,
}

fn fail(msg: String) -> ! {
    eprintln!("error: {msg}");
    std::process::exit(1);
}

/// Build a validated Config from CLI args (standalone mode).
fn config_from_args(args: &Args) -> Result<Config, String> {
    let interval = parse_interval(&args.interval)?;
    if !args.delay.is_finite() || args.delay < 0.0 {
        return Err("invalid delay: must be a finite number >= 0".to_string());
    }
    let (location_mode, fixed_x, fixed_y) = parse_location(&args.location)?;
    let target_workspace = WorkspaceTarget::parse_str(&args.workspace)?;
    let cfg = Config {
        interval,
        button: args.button.into(),
        click_type: args.click_type.into(),
        location_mode,
        fixed_x,
        fixed_y,
        target_clicks: args.count,
        start_delay: Duration::from_secs_f64(args.delay),
        target_workspace,
    };
    cfg.validate()?;
    Ok(cfg)
}

/// Config-update payload for a running daemon (mirrors Python _update_daemon_config).
fn daemon_config_payload(args: &Args) -> Result<Value, String> {
    let interval = parse_interval(&args.interval)?;
    if !args.delay.is_finite() || args.delay < 0.0 {
        return Err("invalid delay: must be a finite number >= 0".to_string());
    }
    // Validate workspace and location now so the daemon error path is clear.
    let _ = WorkspaceTarget::parse_str(&args.workspace)?;
    let (mode, x, y) = parse_location(&args.location)?;
    let mut payload = json!({
        "action": "config",
        "interval": interval.as_secs_f64(),
        "button": Button::from(args.button).as_str(),
        "click_type": ClickType::from(args.click_type).as_str(),
        "target_clicks": args.count,
        "start_delay": args.delay,
        "target_workspace": args.workspace,
    });
    if mode == LocMode::Fixed {
        payload["location_mode"] = json!("fixed");
        payload["fixed_x"] = json!(x);
        payload["fixed_y"] = json!(y);
    } else {
        payload["location_mode"] = json!("current");
    }
    Ok(payload)
}

fn start_standalone_cli(args: &Args) {
    let cfg = match config_from_args(args) {
        Ok(c) => c,
        Err(e) => fail(e),
    };
    let hypr = Arc::new(HyprlandClient::new());
    let engine = Arc::new(AutoClickerEngine::new(
        hypr,
        Arc::new(|running: bool, msg: String| {
            println!("[{}] {}", if running { "RUNNING" } else { "STOPPED" }, msg);
            let _ = std::io::stdout().flush();
        }),
    ));
    engine.set_config(cfg.clone());

    let mut ipc = IpcServer::new(Arc::clone(&engine), None);
    ipc.start();

    let secs = cfg.interval.as_secs_f64();
    println!("{}", "=".repeat(60));
    println!("  Hyprland Mouse Auto Clicker (CLI)");
    println!(
        "  Interval     : {:.1} ms ({:.1} Hz)",
        secs * 1000.0,
        1.0 / secs
    );
    println!(
        "  Button       : {} ({})",
        cfg.button.to_string().to_uppercase(),
        cfg.click_type
    );
    if cfg.location_mode == LocMode::Fixed {
        println!("  Location     : FIXED ({}, {})", cfg.fixed_x, cfg.fixed_y);
    } else {
        println!("  Location     : CURRENT ");
    }
    println!(
        "  Workspace    : {}",
        match cfg.target_workspace {
            WorkspaceTarget::Any => "ANY".to_string(),
            WorkspaceTarget::Id(id) => id.to_string(),
        }
    );
    println!(
        "  Target Clicks: {}",
        if cfg.target_clicks == 0 {
            "INFINITE".to_string()
        } else {
            cfg.target_clicks.to_string()
        }
    );
    println!("  Start Delay  : {}s", cfg.start_delay.as_secs_f64());
    println!("{}", "=".repeat(60));
    println!("Press Ctrl+C to exit CLI.");

    match engine.start() {
        Ok(()) => notify_desktop(
            "AutoClicker Started",
            &format!(
                "Interval: {}ms | Button: {}",
                cfg.interval.as_millis(),
                cfg.button
            ),
        ),
        Err(_) => println!("⚠️ Could not start clicking. Check /dev/uinput permissions."),
    }

    // Exit when the engine stops (Ctrl+C, or a finite count completes).
    while engine.is_running() && !STOP_REQUESTED.load(std::sync::atomic::Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(200));
    }
    if STOP_REQUESTED.load(std::sync::atomic::Ordering::SeqCst) {
        println!("\nStopping AutoClicker...");
        engine.stop();
        ipc.stop();
        notify_desktop("AutoClicker Stopped", "");
    } else {
        ipc.stop();
    }
}

fn run_cli(args: Args) {
    let hypr = Arc::new(HyprlandClient::new());

    // 1. Interactive picker.
    if args.pick {
        println!("Click anywhere on screen to select coordinate...");
        match hypr.pick_coordinate() {
            Some((x, y)) => {
                println!("Selected Screen Coordinate: X={x}, Y={y}");
                println!("Usage Flag: -l {x},{y}");
            }
            None => println!("Selection cancelled."),
        }
        return;
    }

    // 2. Live coordinates.
    if args.coordinates {
        println!("Live Mouse Coordinate Tracker (Press Ctrl+C to stop)...");
        while !STOP_REQUESTED.load(std::sync::atomic::Ordering::SeqCst) {
            match hypr.get_position() {
                Some((x, y)) => {
                    print!("\rCursor Position: X = {x:<5} | Y = {y:<5}");
                }
                None => {
                    print!("\rCursor Position: X = {:<5} | Y = {:<5}", "---", "---");
                }
            }
            let _ = std::io::stdout().flush();
            std::thread::sleep(Duration::from_millis(50));
        }
        println!("\nStopped coordinate tracker.");
        return;
    }

    // 3. GUI flag.
    if args.gui {
        gui::launch_gui();
        return;
    }

    // 4. IPC-driven modes when a daemon/GUI instance is running.
    let status = send_ipc_command(&json!({"action": "status"}));
    let daemon_running = status.is_some();

    if args.toggle {
        if daemon_running {
            let res = send_ipc_command(&json!({"action": "toggle"}));
            let running = res
                .as_ref()
                .and_then(|v| v.get("running"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            println!(
                "AutoClicker state toggled: {}",
                if running { "Started" } else { "Stopped" }
            );
        } else {
            gui::launch_gui();
        }
        return;
    }

    if args.start {
        if daemon_running {
            match daemon_config_payload(&args) {
                Ok(payload) => {
                    if let Some(rep) = send_ipc_command(&payload) {
                        if rep.get("status").and_then(|v| v.as_str()) != Some("ok") {
                            fail(format!(
                                "daemon rejected config: {}",
                                rep.get("message")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("unknown error")
                            ));
                        }
                    }
                }
                Err(e) => fail(e),
            }
            send_ipc_command(&json!({"action": "start"}));
            println!("AutoClicker started on running instance.");
        } else {
            start_standalone_cli(&args);
        }
        return;
    }

    if args.stop {
        if daemon_running {
            send_ipc_command(&json!({"action": "stop"}));
            println!("AutoClicker stopped.");
        } else {
            println!("AutoClicker is not currently running.");
        }
        return;
    }

    if args.status {
        match &status {
            Some(v) => println!(
                "{}",
                serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string())
            ),
            None => println!("AutoClicker daemon is currently offline."),
        }
        return;
    }

    start_standalone_cli(&args);
}

fn main() {
    hyprland::install_signal_handlers();
    let argv: Vec<String> = std::env::args().collect();
    if argv.len() == 1 {
        // No arguments: GUI by default, like the Python launcher.
        gui::launch_gui();
        return;
    }
    let args = Args::parse();
    run_cli(args);
}
