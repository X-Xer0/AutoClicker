use crate::config::{
    ensure_default_profiles, load_profiles, save_profiles, Button, ClickType, Config, LocMode,
    Profile, WorkspaceTarget,
};
use crate::engine::AutoClickerEngine;
use crate::hyprland::{HyprlandClient, STOP_REQUESTED};
use crate::ipc::IpcServer;
use crate::mouse::UInputBackend;
use crate::notify::notify_desktop;
use egui::{
    Color32, Context, RichText, ScrollArea, TextEdit, Vec2, ViewportBuilder, ViewportCommand,
};
use serde_json::json;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// Catppuccin Mocha palette (matches the Python GUI exactly).
const C_BASE: Color32 = Color32::from_rgb(0x1e, 0x1e, 0x2e);
const C_MANTLE: Color32 = Color32::from_rgb(0x18, 0x18, 0x25);
const C_CRUST: Color32 = Color32::from_rgb(0x11, 0x11, 0x1b);
const C_SURFACE: Color32 = Color32::from_rgb(0x31, 0x32, 0x44);
const C_TEXT: Color32 = Color32::from_rgb(0xcd, 0xd6, 0xf4);
const C_SUBTEXT: Color32 = Color32::from_rgb(0xa6, 0xad, 0xc8);
const C_BLUE: Color32 = Color32::from_rgb(0x89, 0xb4, 0xfa);
const C_GREEN: Color32 = Color32::from_rgb(0xa6, 0xe3, 0xa1);
const C_RED: Color32 = Color32::from_rgb(0xf3, 0x8b, 0xa8);
const C_PEACH: Color32 = Color32::from_rgb(0xfa, 0xb3, 0x87);
const C_MAUVE: Color32 = Color32::from_rgb(0xcb, 0xa6, 0xf7);
const C_PERM_BG: Color32 = Color32::from_rgb(0x3b, 0x2d, 0x35);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unit {
    Ms,
    Sec,
    Hz,
}

impl Unit {
    fn label(&self) -> &'static str {
        match self {
            Unit::Ms => "ms",
            Unit::Sec => "sec",
            Unit::Hz => "Hz (Clicks/sec)",
        }
    }
    fn from_label(s: &str) -> Unit {
        match s {
            "sec" => Unit::Sec,
            other if other.starts_with("Hz") => Unit::Hz,
            _ => Unit::Ms,
        }
    }
    fn profile_str(&self) -> &'static str {
        self.label()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RepeatMode {
    Infinite,
    Count,
}

/// Raw mirror of the widget values, shared with the IPC thread so the
/// global hotkey path applies exactly what the GUI shows.
#[derive(Debug, Clone)]
pub struct WidgetSnapshot {
    pub entry_interval: String,
    pub unit: String,
    pub entry_x: String,
    pub entry_y: String,
    pub loc_mode: LocMode,
    pub ws_index: usize,
    pub button: Button,
    pub action: ClickType,
    pub repeat_count: bool,
    pub entry_count: String,
    pub entry_delay: String,
}

impl Default for WidgetSnapshot {
    fn default() -> Self {
        WidgetSnapshot {
            entry_interval: "100".to_string(),
            unit: "ms".to_string(),
            entry_x: "960".to_string(),
            entry_y: "540".to_string(),
            loc_mode: LocMode::Current,
            ws_index: 0,
            button: Button::Left,
            action: ClickType::Single,
            repeat_count: false,
            entry_count: "100".to_string(),
            entry_delay: "0.0".to_string(),
        }
    }
}

/// Build a validated engine Config from widget values. Mirrors the Python
/// _apply_gui_settings_to_engine clamps (interval minimum 1 ms), but invalid
/// numbers are errors instead of silent fallbacks.
pub fn build_config(s: &WidgetSnapshot) -> Result<Config, String> {
    let val: f64 = s
        .entry_interval
        .trim()
        .parse()
        .map_err(|_| "Interval must be a number".to_string())?;
    if !val.is_finite() {
        return Err("Interval must be a finite number".to_string());
    }
    let unit = Unit::from_label(&s.unit);
    let mut secs = match unit {
        Unit::Ms => val / 1000.0,
        Unit::Sec => val,
        Unit::Hz => {
            if val <= 0.0 {
                return Err("Hz value must be > 0".to_string());
            }
            1.0 / val
        }
    };
    if secs < 0.001 {
        secs = 0.001;
    }
    if !secs.is_finite() {
        return Err("Interval must be a finite number".to_string());
    }
    let fixed_x: i32 = s
        .entry_x
        .trim()
        .parse()
        .map_err(|_| "X coordinate must be an integer".to_string())?;
    let fixed_y: i32 = s
        .entry_y
        .trim()
        .parse()
        .map_err(|_| "Y coordinate must be an integer".to_string())?;
    let target_clicks: u64 = if s.repeat_count {
        s.entry_count
            .trim()
            .parse()
            .map_err(|_| "Repeat count must be a non-negative integer".to_string())?
    } else {
        0
    };
    let delay_secs: f64 = s
        .entry_delay
        .trim()
        .parse()
        .map_err(|_| "Start delay must be a number".to_string())?;
    if !delay_secs.is_finite() || delay_secs < 0.0 {
        return Err("Start delay must be a finite number >= 0".to_string());
    }
    let cfg = Config {
        interval: Duration::from_secs_f64(secs),
        button: s.button,
        click_type: s.action,
        location_mode: s.loc_mode,
        fixed_x,
        fixed_y,
        target_clicks,
        start_delay: Duration::from_secs_f64(delay_secs),
        target_workspace: if s.ws_index == 0 {
            WorkspaceTarget::Any
        } else {
            WorkspaceTarget::Id(s.ws_index as i32)
        },
    };
    cfg.validate()?;
    Ok(cfg)
}

fn resolve_setup_script() -> PathBuf {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));
    let candidates = [
        exe_dir.join("setup_permanent_permissions.sh"),
        exe_dir.join("../../setup_permanent_permissions.sh"),
        PathBuf::from("setup_permanent_permissions.sh"),
    ];
    for c in &candidates {
        if c.is_file() {
            return c.clone();
        }
    }
    candidates.into_iter().next().unwrap()
}

type EngineEvent = (bool, String);

struct GuiApp {
    engine: Arc<AutoClickerEngine>,
    #[allow(dead_code)]
    ipc: IpcServer,
    hypr: Arc<HyprlandClient>,
    snapshot: Arc<Mutex<WidgetSnapshot>>,
    ctx_slot: Arc<Mutex<Option<Context>>>,
    setup_script: PathBuf,

    // Widgets
    loc_mode: LocMode,
    entry_x: String,
    entry_y: String,
    ws_index: usize,
    entry_interval: String,
    unit: Unit,
    slider_ms: f32,
    button: Button,
    action: ClickType,
    repeat_mode: RepeatMode,
    entry_count: String,
    entry_delay: String,

    // Status / monitoring
    badge_text: String,
    badge_bg: Color32,
    badge_fg: Color32,
    cursor_pos: Option<(i32, i32)>,
    uinput_ok: bool,
    last_cursor_poll: Instant,
    last_perm_check: Instant,
    event_rx: Receiver<EngineEvent>,
    notice: Option<String>,

    // Profiles
    profile_names: Vec<String>,
    selected_profile: Option<usize>,
    show_save_dialog: bool,
    save_name: String,

    // Async workers
    pick_rx: Option<Receiver<Option<(i32, i32)>>>,
    fix_rx: Option<Receiver<Result<(), String>>>,
}

impl GuiApp {
    fn current_snapshot(&self) -> WidgetSnapshot {
        WidgetSnapshot {
            entry_interval: self.entry_interval.clone(),
            unit: self.unit.profile_str().to_string(),
            entry_x: self.entry_x.clone(),
            entry_y: self.entry_y.clone(),
            loc_mode: self.loc_mode,
            ws_index: self.ws_index,
            button: self.button,
            action: self.action,
            repeat_count: self.repeat_mode == RepeatMode::Count,
            entry_count: self.entry_count.clone(),
            entry_delay: self.entry_delay.clone(),
        }
    }

    fn do_start(&mut self) {
        let snap = self.current_snapshot();
        let cfg = match build_config(&snap) {
            Ok(c) => c,
            Err(msg) => {
                self.notice = Some(msg);
                return;
            }
        };
        self.engine.set_config(cfg.clone());
        match self.engine.start() {
            Ok(()) => notify_desktop(
                "AutoClicker Started",
                &format!(
                    "Interval: {}ms | Button: {}",
                    cfg.interval.as_millis(),
                    cfg.button
                ),
            ),
            Err(_) => {
                if !UInputBackend::is_uinput_writable() {
                    self.uinput_ok = false;
                    self.notice = Some(format!(
                        "Permissions Needed: Cannot start: /dev/uinput is not writable.\n\
                         Click 'Fix Permanently' or run:\nsudo {}",
                        self.setup_script.display()
                    ));
                }
            }
        }
    }

    fn do_stop(&mut self) {
        self.engine.stop();
        notify_desktop("AutoClicker Stopped", "");
    }

    fn on_pick(&mut self, ctx: &Context) {
        ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
        let hypr = Arc::clone(&self.hypr);
        let ctx_slot = Arc::clone(&self.ctx_slot);
        let (tx, rx) = channel();
        self.pick_rx = Some(rx);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            let coord = hypr.pick_coordinate();
            let _ = tx.send(coord);
            if let Some(c) = ctx_slot.lock().unwrap().clone() {
                c.send_viewport_cmd(ViewportCommand::Minimized(false));
                c.request_repaint();
            }
        });
    }

    fn on_lock_current_workspace(&mut self) {
        if let Some(id) = self.hypr.get_active_workspace() {
            if (1..=10).contains(&id) {
                self.ws_index = id as usize;
            }
        }
    }

    fn on_fix_permissions(&mut self) {
        if !self.setup_script.is_file() {
            self.notice = Some(format!(
                "Error: Setup script not found: {}",
                self.setup_script.display()
            ));
            return;
        }
        let script = self.setup_script.clone();
        let (tx, rx) = channel();
        self.fix_rx = Some(rx);
        std::thread::spawn(move || {
            let result = std::process::Command::new("pkexec")
                .arg(&script)
                .status()
                .map_err(|e| e.to_string())
                .and_then(|s| {
                    if s.success() {
                        Ok(())
                    } else {
                        Err(format!("pkexec exited with {s}"))
                    }
                });
            let _ = tx.send(result);
        });
    }

    fn refresh_profile_names(&mut self) {
        let (profiles, _err) = load_profiles();
        self.profile_names = profiles.iter().map(|(n, _)| n.clone()).collect();
        if self.selected_profile.is_none() && !self.profile_names.is_empty() {
            self.selected_profile = Some(0);
        }
        if let Some(i) = self.selected_profile {
            if i >= self.profile_names.len() {
                self.selected_profile = if self.profile_names.is_empty() {
                    None
                } else {
                    Some(0)
                };
            }
        }
    }

    fn on_save_profile(&mut self) {
        let name = self.save_name.trim().to_string();
        if name.is_empty() {
            return;
        }
        let (mut profiles, _err) = load_profiles();
        let p = Profile {
            interval: self.entry_interval.clone(),
            unit: self.unit.profile_str().to_string(),
            button: self.button.as_str().to_string(),
            action: self.action.as_str().to_string(),
            loc: self.loc_mode.as_str().to_string(),
            x: Some(self.entry_x.clone()),
            y: Some(self.entry_y.clone()),
            workspace: Some(match self.ws_index {
                0 => "All Workspaces (Any)".to_string(),
                i => format!("Workspace {i}"),
            }),
            repeat: Some(
                match self.repeat_mode {
                    RepeatMode::Infinite => "infinite",
                    RepeatMode::Count => "count",
                }
                .to_string(),
            ),
            count: Some(self.entry_count.clone()),
            delay: Some(self.entry_delay.clone()),
        };
        match profiles.iter_mut().find(|(n, _)| *n == name) {
            Some((_, existing)) => *existing = p,
            None => profiles.push((name.clone(), p)),
        }
        match save_profiles(&profiles) {
            Ok(()) => {
                self.refresh_profile_names();
                if let Some(pos) = self.profile_names.iter().position(|n| *n == name) {
                    self.selected_profile = Some(pos);
                }
                self.notice = Some(format!("Profile '{name}' saved successfully!"));
            }
            Err(e) => {
                self.notice = Some(format!("Could not save profile: {e}"));
            }
        }
        self.show_save_dialog = false;
    }

    fn on_load_profile(&mut self) {
        let Some(idx) = self.selected_profile else {
            return;
        };
        let Some(name) = self.profile_names.get(idx).cloned() else {
            return;
        };
        let (profiles, _err) = load_profiles();
        let Some(p) = profiles
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, p)| p.clone())
        else {
            return;
        };
        if !p.interval.is_empty() {
            self.entry_interval = p.interval.clone();
        }
        if !p.unit.is_empty() {
            self.unit = Unit::from_label(&p.unit);
        }
        if let Ok(b) = Button::parse(&p.button) {
            self.button = b;
        }
        if let Ok(a) = ClickType::parse(&p.action) {
            self.action = a;
        }
        if let Ok(m) = LocMode::parse(&p.loc) {
            self.loc_mode = m;
        }
        if let Some(x) = &p.x {
            self.entry_x = x.clone();
        }
        if let Some(y) = &p.y {
            self.entry_y = y.clone();
        }
        if let Some(ws) = &p.workspace {
            self.ws_index = match WorkspaceTarget::parse_str(ws) {
                Ok(WorkspaceTarget::Id(id)) if (1..=10).contains(&id) => id as usize,
                _ => 0,
            };
        }
        if let Some(r) = &p.repeat {
            self.repeat_mode = if r == "count" {
                RepeatMode::Count
            } else {
                RepeatMode::Infinite
            };
        }
        if let Some(c) = &p.count {
            self.entry_count = c.clone();
        }
        if let Some(d) = &p.delay {
            self.entry_delay = d.clone();
        }
        // Sync slider from the loaded interval, as the Python GUI does.
        if self.unit == Unit::Ms {
            if let Ok(v) = self.entry_interval.trim().parse::<f32>() {
                self.slider_ms = v.clamp(1.0, 1000.0);
            }
        }
    }

    fn apply_quick_preset(&mut self, ms: u32) {
        self.unit = Unit::Ms;
        self.entry_interval = ms.to_string();
        self.slider_ms = ms as f32;
    }

    fn cps_text(&self) -> String {
        let Ok(val) = self.entry_interval.trim().parse::<f64>() else {
            return "(- Clicks/sec)".to_string();
        };
        let cps = match self.unit {
            Unit::Ms => {
                if val > 0.0 {
                    1000.0 / val
                } else {
                    0.0
                }
            }
            Unit::Sec => {
                if val > 0.0 {
                    1.0 / val
                } else {
                    0.0
                }
            }
            Unit::Hz => val,
        };
        if !cps.is_finite() {
            return "(- Clicks/sec)".to_string();
        }
        format!("({cps:.1} Clicks/sec)")
    }

    fn drain_events(&mut self) {
        while let Ok((running, msg)) = self.event_rx.try_recv() {
            if running && msg.starts_with("Paused") {
                self.badge_text = format!(" {} ", msg.to_uppercase());
                self.badge_bg = C_PEACH;
                self.badge_fg = C_CRUST;
            } else if running {
                self.badge_text = " CLICKING... ".to_string();
                self.badge_bg = C_GREEN;
                self.badge_fg = C_CRUST;
            } else if msg == "Stopped" {
                self.badge_text = " READY ".to_string();
                self.badge_bg = C_SURFACE;
                self.badge_fg = C_TEXT;
            } else {
                self.badge_text = format!(" {} ", msg.to_uppercase());
                self.badge_bg = C_RED;
                self.badge_fg = C_CRUST;
            }
        }
        // Async worker results.
        if let Some(rx) = &self.pick_rx {
            if let Ok(coord) = rx.try_recv() {
                self.pick_rx = None;
                if let Some((x, y)) = coord {
                    self.loc_mode = LocMode::Fixed;
                    self.entry_x = x.to_string();
                    self.entry_y = y.to_string();
                }
            }
        }
        if let Some(rx) = &self.fix_rx {
            if let Ok(result) = rx.try_recv() {
                self.fix_rx = None;
                self.notice = Some(match result {
                    Ok(()) => {
                        "Permissions Fixed: Permanent /dev/uinput permissions have been applied! Clicks are now enabled across reboots.".to_string()
                    }
                    Err(e) => format!(
                        "Setup Notice: Authentication cancelled or failed: {e}\nYou can also run in terminal:\nsudo {}",
                        self.setup_script.display()
                    ),
                });
            }
        }
    }
}

impl Drop for GuiApp {
    fn drop(&mut self) {
        self.engine.stop();
    }
}

fn card(fill: Color32) -> egui::Frame {
    egui::Frame::new()
        .fill(fill)
        .corner_radius(6.0)
        .inner_margin(12.0)
}

fn title_label(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(11.0).strong().color(C_BLUE));
}

fn entry(ui: &mut egui::Ui, value: &mut String, width: f32) -> egui::Response {
    ui.add(
        TextEdit::singleline(value)
            .desired_width(width)
            .background_color(C_CRUST)
            .text_color(C_TEXT),
    )
}

impl eframe::App for GuiApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        ui.style_mut().spacing.slider_width = 330.0;
        {
            let mut slot = self.ctx_slot.lock().unwrap();
            *slot = Some(ctx.clone());
        }
        if STOP_REQUESTED.load(std::sync::atomic::Ordering::SeqCst) {
            self.engine.stop();
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        self.drain_events();
        // Mirror widgets for the IPC thread.
        {
            let snap = self.current_snapshot();
            *self.snapshot.lock().unwrap() = snap;
        }
        // Live cursor tracker (10 Hz) and permission monitor (2 s).
        let now = Instant::now();
        if now.duration_since(self.last_cursor_poll) >= Duration::from_millis(100) {
            self.cursor_pos = self.hypr.get_position();
            self.last_cursor_poll = now;
        }
        if now.duration_since(self.last_perm_check) >= Duration::from_secs(2) {
            self.uinput_ok = UInputBackend::is_uinput_writable();
            self.last_perm_check = now;
        }
        ctx.request_repaint_after(Duration::from_millis(100));

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(C_BASE)
                    .inner_margin(egui::Margin::same(14)),
            )
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.set_width(ui.available_width());
                        self.build_content(ui, &ctx);
                    });
            });
    }
}

impl GuiApp {
    fn build_content(&mut self, ui: &mut egui::Ui, ctx: &Context) {
        // 1. Header with title and status badge.
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("⚡ HYPRLAND AUTO CLICKER")
                    .size(15.0)
                    .strong()
                    .color(C_TEXT),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(self.badge_text.clone())
                        .strong()
                        .color(self.badge_fg)
                        .background_color(self.badge_bg),
                );
            });
        });
        ui.add_space(10.0);

        // 2. Permission banner.
        if !self.uinput_ok {
            let mut fix = false;
            card(C_PERM_BG)
                .stroke(egui::Stroke::new(1.0, C_RED))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(
                                "⚠️ /dev/uinput permissions missing. Clicks will not fire.",
                            )
                            .size(9.0)
                            .strong()
                            .color(C_RED),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("⚡ Fix Permanently").strong().color(C_CRUST),
                                    )
                                    .fill(C_PEACH),
                                )
                                .clicked()
                            {
                                fix = true;
                            }
                        });
                    });
                });
            if fix {
                self.on_fix_permissions();
            }
            ui.add_space(8.0);
        }

        // 3. Location and cursor card.
        let mut pick = false;
        card(C_MANTLE).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                title_label(ui, "📍 Click Location");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let text = match self.cursor_pos {
                        Some((x, y)) => format!("Cursor: X={x:<4} | Y={y:<4}"),
                        None => "Cursor: X=--- | Y=---".to_string(),
                    };
                    ui.label(
                        RichText::new(text)
                            .strong()
                            .color(C_SUBTEXT)
                            .background_color(C_SURFACE),
                    );
                });
            });
            ui.add_space(4.0);
            ui.radio_value(
                &mut self.loc_mode,
                LocMode::Current,
                "Follow Current Mouse Cursor",
            );
            ui.horizontal(|ui| {
                ui.radio_value(
                    &mut self.loc_mode,
                    LocMode::Fixed,
                    "Fixed Screen Coordinates:",
                );
                ui.label("X:");
                entry(ui, &mut self.entry_x, 48.0);
                ui.label("Y:");
                entry(ui, &mut self.entry_y, 48.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("🎯 Pick (slurp)").strong().color(C_CRUST),
                            )
                            .fill(C_BLUE),
                        )
                        .clicked()
                    {
                        pick = true;
                    }
                });
            });
        });
        if pick {
            self.on_pick(ctx);
        }
        ui.add_space(6.0);

        // 3.5 Workspace guard card.
        let mut lock_current = false;
        card(C_MANTLE).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            title_label(ui, "🔒 Workspace Guard (Auto-Pause on Switch)");
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Active On:");
                let selected = match self.ws_index {
                    0 => "All Workspaces (Any)".to_string(),
                    i => format!("Workspace {i}"),
                };
                egui::ComboBox::from_id_salt("workspace_guard")
                    .selected_text(selected)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.ws_index, 0usize, "All Workspaces (Any)");
                        for i in 1..=10usize {
                            ui.selectable_value(&mut self.ws_index, i, format!("Workspace {i}"));
                        }
                    });
                if ui
                    .add(
                        egui::Button::new(RichText::new("📌 Current Ws").strong().color(C_CRUST))
                            .fill(C_MAUVE),
                    )
                    .clicked()
                {
                    lock_current = true;
                }
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "Automatically pauses clicks when you switch to another virtual desktop.",
                )
                .italics()
                .color(C_SUBTEXT)
                .size(9.0),
            );
        });
        if lock_current {
            self.on_lock_current_workspace();
        }
        ui.add_space(6.0);

        // 4. Click speed and presets card.
        let mut preset: Option<u32> = None;
        card(C_MANTLE).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            title_label(ui, "⏱️ Click Frequency & Speed");
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                for (label, ms) in [
                    ("500 CPS", 2u32),
                    ("100 CPS", 10),
                    ("50 CPS", 20),
                    ("20 CPS", 50),
                    ("10 CPS", 100),
                    ("1 CPS", 1000),
                ] {
                    if ui
                        .add(
                            egui::Button::new(RichText::new(label).strong().size(9.0))
                                .fill(C_SURFACE),
                        )
                        .clicked()
                    {
                        preset = Some(ms);
                    }
                }
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label("Interval:");
                let resp = entry(ui, &mut self.entry_interval, 56.0);
                if resp.changed() && self.unit == Unit::Ms {
                    if let Ok(v) = self.entry_interval.trim().parse::<f32>() {
                        self.slider_ms = v.clamp(1.0, 1000.0);
                    }
                }
                egui::ComboBox::from_id_salt("interval_unit")
                    .selected_text(self.unit.label())
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.unit, Unit::Ms, "ms");
                        ui.selectable_value(&mut self.unit, Unit::Sec, "sec");
                        ui.selectable_value(&mut self.unit, Unit::Hz, "Hz (Clicks/sec)");
                    });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(self.cps_text()).color(C_SUBTEXT).size(9.0));
                });
            });
            let slider_resp =
                ui.add(egui::Slider::new(&mut self.slider_ms, 1.0..=1000.0).show_value(false));
            if slider_resp.changed() {
                self.unit = Unit::Ms;
                self.entry_interval = (self.slider_ms as i32).to_string();
            }
        });
        if let Some(ms) = preset {
            self.apply_quick_preset(ms);
        }
        ui.add_space(6.0);

        // 5. Mouse button and action card.
        card(C_MANTLE).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            title_label(ui, "🖱️ Mouse Button & Action");
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Button:");
                ui.radio_value(&mut self.button, Button::Left, "Left");
                ui.radio_value(&mut self.button, Button::Right, "Right");
                ui.radio_value(&mut self.button, Button::Middle, "Middle");
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Action:");
                ui.radio_value(&mut self.action, ClickType::Single, "Single");
                ui.radio_value(&mut self.action, ClickType::Double, "Double");
                ui.radio_value(&mut self.action, ClickType::Triple, "Triple");
                ui.radio_value(&mut self.action, ClickType::HoldDown, "Hold");
            });
        });
        ui.add_space(6.0);

        // 6. Repeat count and start delay card.
        card(C_MANTLE).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            title_label(ui, "🔄 Repeat Count & Start Delay");
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.radio_value(
                    &mut self.repeat_mode,
                    RepeatMode::Infinite,
                    "Infinite (Until Stopped)",
                );
                ui.radio_value(&mut self.repeat_mode, RepeatMode::Count, "Repeat Count:");
                entry(ui, &mut self.entry_count, 64.0);
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Start Delay (sec):");
                entry(ui, &mut self.entry_delay, 56.0);
            });
        });
        ui.add_space(6.0);

        // 7. Configuration profiles card.
        let mut load_clicked = false;
        let mut save_clicked = false;
        card(C_MANTLE).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            title_label(ui, "💾 Configuration Profiles");
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let selected = self
                    .selected_profile
                    .and_then(|i| self.profile_names.get(i))
                    .cloned()
                    .unwrap_or_default();
                let width = (ui.available_width() - 130.0).max(80.0);
                egui::ComboBox::from_id_salt("profile_combo")
                    .selected_text(if selected.is_empty() {
                        "Select profile".to_string()
                    } else {
                        selected
                    })
                    .width(width)
                    .show_ui(ui, |ui| {
                        for (i, name) in self.profile_names.iter().enumerate() {
                            ui.selectable_value(&mut self.selected_profile, Some(i), name.clone());
                        }
                    });
                if ui
                    .add(
                        egui::Button::new(RichText::new("Load").strong().color(C_CRUST))
                            .fill(C_BLUE),
                    )
                    .clicked()
                {
                    load_clicked = true;
                }
                if ui
                    .add(
                        egui::Button::new(RichText::new("Save").strong().color(C_CRUST))
                            .fill(C_GREEN),
                    )
                    .clicked()
                {
                    save_clicked = true;
                }
            });
        });
        if load_clicked {
            self.on_load_profile();
        }
        if save_clicked {
            self.show_save_dialog = true;
            self.save_name.clear();
        }
        ui.add_space(6.0);

        // 8. Main start/stop buttons.
        let mut start_clicked = false;
        let mut stop_clicked = false;
        ui.horizontal(|ui| {
            let half = (ui.available_width() / 2.0 - 3.0).max(80.0);
            if ui
                .add(
                    egui::Button::new(
                        RichText::new("▶ START CLICKER")
                            .size(15.0)
                            .strong()
                            .color(C_CRUST),
                    )
                    .fill(C_GREEN)
                    .min_size(Vec2::new(half, 36.0)),
                )
                .clicked()
            {
                start_clicked = true;
            }
            if ui
                .add(
                    egui::Button::new(
                        RichText::new("⏹ STOP CLICKER")
                            .size(15.0)
                            .strong()
                            .color(C_CRUST),
                    )
                    .fill(C_RED)
                    .min_size(Vec2::new(half, 36.0)),
                )
                .clicked()
            {
                stop_clicked = true;
            }
        });
        if start_clicked {
            self.do_start();
        }
        if stop_clicked {
            self.do_stop();
        }
        ui.add_space(10.0);

        // Notice line (errors, profile results, permission fix result).
        if let Some(text) = self.notice.clone() {
            let mut dismiss = false;
            card(C_SURFACE).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&text).color(C_TEXT).size(10.0));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("✕").clicked() {
                            dismiss = true;
                        }
                    });
                });
            });
            if dismiss {
                self.notice = None;
            }
            ui.add_space(8.0);
        }

        // 9. Global hotkey footer.
        card(C_MANTLE).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("⚡ Global Hotkey: SUPER + ALT + 1")
                        .strong()
                        .color(C_MAUVE),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new("(Works in all apps)")
                            .italics()
                            .color(C_SUBTEXT)
                            .size(9.0),
                    );
                });
            });
        });

        // Save-profile dialog.
        if self.show_save_dialog {
            let mut do_save = false;
            let mut do_cancel = false;
            egui::Window::new("Save Profile")
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.label("Enter preset profile name:");
                    ui.add(TextEdit::singleline(&mut self.save_name).desired_width(240.0));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Save").clicked() {
                            do_save = true;
                        }
                        if ui.button("Cancel").clicked() {
                            do_cancel = true;
                        }
                    });
                });
            if do_save {
                self.on_save_profile();
            }
            if do_cancel {
                self.show_save_dialog = false;
            }
        }
    }
}

fn gui_ipc_callback(
    engine: Arc<AutoClickerEngine>,
    snapshot: Arc<Mutex<WidgetSnapshot>>,
) -> crate::ipc::CmdCallback {
    Arc::new(
        move |action: &str, _req: &serde_json::Value| -> Option<serde_json::Value> {
            match action {
                "toggle" => {
                    if engine.is_running() {
                        engine.stop();
                        notify_desktop("AutoClicker", "Status: Stopped");
                        Some(json!({"status": "ok", "running": false}))
                    } else {
                        let snap = snapshot.lock().unwrap().clone();
                        let cfg = match build_config(&snap) {
                            Ok(c) => c,
                            Err(msg) => return Some(json!({"status": "error", "message": msg})),
                        };
                        engine.set_config(cfg.clone());
                        match engine.start() {
                            Ok(()) => {
                                notify_desktop(
                                    "AutoClicker Started",
                                    &format!(
                                        "Interval: {}ms | Button: {}",
                                        cfg.interval.as_millis(),
                                        cfg.button
                                    ),
                                );
                                Some(json!({"status": "ok", "running": true}))
                            }
                            Err(_) => Some(json!({
                                "status": "ok",
                                "running": engine.is_running()
                            })),
                        }
                    }
                }
                "start" => {
                    let snap = snapshot.lock().unwrap().clone();
                    let cfg = match build_config(&snap) {
                        Ok(c) => c,
                        Err(msg) => return Some(json!({"status": "error", "message": msg})),
                    };
                    engine.set_config(cfg.clone());
                    if engine.start().is_ok() {
                        notify_desktop(
                            "AutoClicker Started",
                            &format!(
                                "Interval: {}ms | Button: {}",
                                cfg.interval.as_millis(),
                                cfg.button
                            ),
                        );
                    }
                    Some(json!({"status": "ok", "running": engine.is_running()}))
                }
                "stop" => {
                    engine.stop();
                    notify_desktop("AutoClicker Stopped", "");
                    Some(json!({"status": "ok", "running": false}))
                }
                _ => None,
            }
        },
    )
}

pub fn launch_gui() {
    ensure_default_profiles();
    let hypr = Arc::new(HyprlandClient::new());
    let (ev_tx, ev_rx): (Sender<EngineEvent>, Receiver<EngineEvent>) = channel();
    let engine = Arc::new(AutoClickerEngine::new(
        Arc::clone(&hypr),
        Arc::new(move |running, msg| {
            let _ = ev_tx.send((running, msg));
        }),
    ));
    let snapshot = Arc::new(Mutex::new(WidgetSnapshot::default()));
    let callback = gui_ipc_callback(Arc::clone(&engine), Arc::clone(&snapshot));
    let mut ipc = IpcServer::new(Arc::clone(&engine), Some(callback));
    ipc.start();

    let (profiles, _load_err) = load_profiles();
    let profile_names: Vec<String> = profiles.iter().map(|(n, _)| n.clone()).collect();
    let selected_profile = if profile_names.is_empty() {
        None
    } else {
        Some(0)
    };

    let initial_uinput_ok = engine.uinput_writable;
    let app = GuiApp {
        engine,
        ipc,
        hypr,
        snapshot,
        ctx_slot: Arc::new(Mutex::new(None)),
        setup_script: resolve_setup_script(),
        loc_mode: LocMode::Current,
        entry_x: "960".to_string(),
        entry_y: "540".to_string(),
        ws_index: 0,
        entry_interval: "100".to_string(),
        unit: Unit::Ms,
        slider_ms: 100.0,
        button: Button::Left,
        action: ClickType::Single,
        repeat_mode: RepeatMode::Infinite,
        entry_count: "100".to_string(),
        entry_delay: "0.0".to_string(),
        badge_text: " READY ".to_string(),
        badge_bg: C_SURFACE,
        badge_fg: C_TEXT,
        cursor_pos: None,
        uinput_ok: initial_uinput_ok,
        last_cursor_poll: Instant::now() - Duration::from_millis(200),
        last_perm_check: Instant::now(),
        event_rx: ev_rx,
        notice: None,
        profile_names,
        selected_profile,
        show_save_dialog: false,
        save_name: String::new(),
        pick_rx: None,
        fix_rx: None,
    };

    let viewport = ViewportBuilder::default()
        .with_app_id("hypr-autoclicker")
        .with_title("Hyprland Auto Clicker")
        .with_inner_size([540.0, 760.0])
        .with_min_inner_size([440.0, 500.0]);
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    let result = eframe::run_native(
        "Hyprland Auto Clicker",
        options,
        Box::new(move |cc| {
            let mut visuals = egui::Visuals::dark();
            visuals.panel_fill = C_BASE;
            visuals.window_fill = C_MANTLE;
            visuals.override_text_color = Some(C_TEXT);
            visuals.widgets.noninteractive.bg_fill = C_SURFACE;
            visuals.widgets.inactive.bg_fill = C_SURFACE;
            visuals.widgets.inactive.weak_bg_fill = C_SURFACE;
            visuals.widgets.hovered.bg_fill = C_BLUE;
            visuals.widgets.active.bg_fill = C_BLUE;
            visuals.selection.bg_fill = C_BLUE;
            cc.egui_ctx.set_visuals(visuals);
            Ok(Box::new(app))
        }),
    );
    if let Err(e) = result {
        eprintln!("GUI error: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_config_defaults() {
        let cfg = build_config(&WidgetSnapshot::default()).unwrap();
        assert_eq!(cfg.interval, Duration::from_millis(100));
        assert_eq!(cfg.button, Button::Left);
        assert_eq!(cfg.click_type, ClickType::Single);
        assert_eq!(cfg.location_mode, LocMode::Current);
        assert_eq!(cfg.target_clicks, 0);
        assert_eq!(cfg.target_workspace, WorkspaceTarget::Any);
    }

    #[test]
    fn build_config_units_and_clamps() {
        let s = WidgetSnapshot {
            unit: "sec".to_string(),
            entry_interval: "0.5".to_string(),
            ..Default::default()
        };
        assert_eq!(
            build_config(&s).unwrap().interval,
            Duration::from_millis(500)
        );
        let s = WidgetSnapshot {
            unit: "Hz (Clicks/sec)".to_string(),
            entry_interval: "20".to_string(),
            ..Default::default()
        };
        assert_eq!(
            build_config(&s).unwrap().interval,
            Duration::from_millis(50)
        );
        // Python clamp: tiny intervals become 1 ms in the GUI path.
        let s = WidgetSnapshot {
            entry_interval: "0".to_string(),
            ..Default::default()
        };
        assert_eq!(build_config(&s).unwrap().interval, Duration::from_millis(1));
    }

    #[test]
    fn build_config_rejects_bad_fields() {
        let s = WidgetSnapshot {
            entry_x: "abc".to_string(),
            ..Default::default()
        };
        assert!(build_config(&s).unwrap_err().contains("X coordinate"));
        let s = WidgetSnapshot {
            entry_interval: "xyz".to_string(),
            ..Default::default()
        };
        assert!(build_config(&s).is_err());
        let s = WidgetSnapshot {
            repeat_count: true,
            entry_count: "-3".to_string(),
            ..Default::default()
        };
        assert!(build_config(&s).is_err());
        let s = WidgetSnapshot {
            entry_delay: "-1".to_string(),
            ..Default::default()
        };
        assert!(build_config(&s).is_err());
        let s = WidgetSnapshot {
            ws_index: 3,
            ..Default::default()
        };
        assert_eq!(
            build_config(&s).unwrap().target_workspace,
            WorkspaceTarget::Id(3)
        );
    }
}
