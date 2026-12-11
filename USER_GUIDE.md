# 📖 User Guide: Hyprland Mouse Auto Clicker (`hypr-autoclicker`)

This guide explains how to run, configure, and customize the **GUI** and **CLI** versions of **`hypr-autoclicker`**, configure **permanent permissions across reboots**, use the **App Launcher (`Win + D`)**, use the **Workspace Guard (Auto-Pause on switch)**, and manage the global hotkey (**`SUPER + ALT + 1`**).

The app is a single Rust binary (`cargo build --release --locked`, installed to `~/.local/bin/hypr-autoclicker` by `./setup.sh`). There is no Python runtime or virtualenv anymore. Existing commands, profiles, and keybinds keep working unchanged.

---

## ⚡ 1. Permanent Fix for `/dev/uinput` Permissions (Across Every Reboot)

If you had to run `sudo chmod 660 /dev/uinput` after every shutdown or restart, this is now solved permanently.

### Why It Happened
On Arch Linux with Wayland, the kernel `uinput` module was not set to load automatically during early boot, and `/etc/modules-load.d/` and `/etc/tmpfiles.d/` were unconfigured. As a result, upon each restart, the kernel reset `/dev/uinput` to default root-only permissions before udev could match it.

### One-Time Permanent Fix
Run this script once in your terminal:
```bash
sudo ~/AutoClicker/setup_permanent_permissions.sh
```
*Alternatively, click the **"⚡ Fix Permanently"** button directly inside the GUI!*

What this script configures automatically (each file written atomically):
1. **`/etc/modules-load.d/uinput.conf`**: Ensures the kernel loads `uinput` module at boot time.
2. **`/etc/udev/rules.d/99-uinput.rules`**: Applies static node rules and user access tags.
3. **`/etc/tmpfiles.d/uinput.conf`**: Sets `0660 root:input` on `/dev/uinput` via systemd-tmpfiles before any user session starts.

**Result**: You will **NEVER** have to manually run `chmod` or `chgrp` ever again after reboots or shutdowns!

---

## 🔒 2. Workspace Guard (Auto-Pause When Switching Desktops)

Hyprland provides multiple virtual desktops (`SUPER + 1`, `SUPER + 2`, etc.). If you want an autoclicker to run on an app (e.g. Roblox on Workspace 2) without accidentally clicking on Workspace 1 when you switch tabs, use **Workspace Guard**:

- **In the GUI**:
  - In the **🔒 Workspace Guard** card, select **Active On**: e.g. `Workspace 2` (or click **📌 Current Ws**).
  - While on Workspace 2: Clicks run at full speed.
  - When you switch to Workspace 1, 3, etc. (`SUPER + 1`): Clicks **pause automatically**. Your cursor and other workspaces remain 100% untouched.
  - When you switch back to Workspace 2: Clicks **instantly resume**!
- **In the CLI**:
  - Pass the `-w` or `--workspace` flag:
    ```bash
    hypr-autoclicker -i 50ms -w 2
    ```

---

## 🚀 3. Launching from App Launcher (`Win + D`)

You no longer need to open a terminal to launch the app!
- Press **`Win + D`** (or your JaKooLit Rofi launcher hotkey).
- Type **`Auto Clicker`** or **`hypr`**.
- Select **Hyprland Auto Clicker** and press Enter.

The `.desktop` launcher is installed at:
```bash
~/.local/share/applications/hypr-autoclicker.desktop
```

---

## 🪟 4. Hyprland Tiling & Floating Responsiveness

The app is now fully optimized for Hyprland window management:

1. **Automatic Floating by Default**:
   Legacy configs (`~/.config/hypr/UserConfigs/WindowRules.conf`):
   ```ini
   windowrule = match:class ^(hypr-autoclicker)$, float on, size 540 760, center on
   ```
   Current Lua configs (`~/.config/hypr/UserConfigs/user_window_rules.lua`) get the equivalent `apply_window_rule` block. The Rust window reports the Wayland app ID `hypr-autoclicker`, so the rule matches exactly as before.

2. **Responsive Tiling (SUPER + SPACE)**:
   If you tile the window or place it in a split with games or browsers, the UI features an elastic, scrollable container with mousewheel support. No buttons, sliders, or text fields will ever be clipped or cut off!

---

## ⌨️ 5. Global Keyboard Shortcut (`SUPER + ALT + 1`)

The global shortcut is registered by `./setup.sh` in whichever config form you use (legacy `.conf` `bindd` line or Lua `bind(...)` call, see README) inside a marked managed block, with a backup of your config file kept alongside it.

### How the Shortcut Works:
- **When the GUI is Open**: Pressing **`SUPER + ALT + 1`** toggles auto-clicking on/off using the exact interval, location, and button settings currently selected in your GUI, updates the START/STOP button, and sends a desktop notification. Built-in 350ms debounce prevents double-triggering.
- **When the GUI is Closed**: Pressing **`SUPER + ALT + 1`** immediately launches the GUI for you.

---

## 🖥️ 6. GUI Features & Controls

- **Speed Quick Presets**:
  Click preset pills for instant speed selection:
  `500 CPS (2ms)` • `100 CPS (10ms)` • `50 CPS (20ms)` • `20 CPS (50ms)` • `10 CPS (100ms)` • `1 CPS (1s)`.
- **Bidirectional Slider & Entry**:
  Move the slider to adjust ms smoothly, or type exact values in `ms`, `sec`, or `Hz`.
- **Live Cursor Tracking & Visual Picker**:
  Real-time X, Y tracking + **🎯 Pick (slurp)** button to click any spot on screen.
- **Workspace Guard**:
  Lock clicks to `Any` or a specific workspace (`1` to `10`) with automatic pause.
- **Mouse Button & Action**:
  Left, Right, Middle button; Single, Double, Triple, or Hold down. The button is always released when you stop, when the count completes, or when Workspace Guard pauses.
- **Repeat Limits & Start Delay**:
  Infinite vs exact count limit (e.g. 500 clicks), plus start countdown delay.
- **Configuration Profiles**:
  Save and load profiles (saved in `~/.config/hypr-autoclicker/profiles.json`, atomically written). Old profile files load unchanged.

Invalid field values (for example a non-numeric X coordinate) now show an error and refuse to start instead of silently clicking at wrong defaults.

---

## 💻 7. CLI Quick Reference

```bash
# 50ms right-clicker locked to Workspace 2
hypr-autoclicker -i 50ms -b right -w 2

# 100 clicks at screen coordinates (960, 540) at 20Hz
hypr-autoclicker -i 20Hz -l 960,540 -c 100

# Interactively pick screen coordinate using slurp
hypr-autoclicker --pick

# Live track mouse cursor position in terminal
hypr-autoclicker --coordinates

# Toggle clicking or launch GUI
hypr-autoclicker --toggle
```

Interval strings accept `ms`, `s`, `m`, and `Hz` suffixes (e.g. `100ms`, `0.5s`, `10Hz`, `2m`). Minimum interval is 1 ms; zero, negative, and non-finite values are rejected. Fixed-coordinate mode works on Hyprland ≥ 0.57 (Lua dispatch) as well as older releases (classic dispatch) — the app detects the working form automatically.

---

## 🔐 8. IPC & Security Notes

The running GUI/CLI instance listens on `$XDG_RUNTIME_DIR/hypr-autoclicker.sock` (mode `0600`). Only processes running as your own user can talk to it (peer UID is checked per connection), a second instance never steals a live instance's socket, and every `config` update is fully validated before it is applied. The old `/tmp/hypr-autoclicker.sock` path and `/tmp/hypr-autoclicker-toggle.lock` file are no longer used; always control the app through the `hypr-autoclicker` binary itself (`--toggle`, `--start`, `--stop`, `--status`).
