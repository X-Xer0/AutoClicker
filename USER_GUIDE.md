# 📖 User Guide: Hyprland Mouse Auto Clicker (`hypr-autoclicker`)

This guide explains how to run, configure, and customize the **GUI** and **CLI** versions of **`hypr-autoclicker`**, configure **permanent permissions across reboots**, use the **App Launcher (`Win + D`)**, use the **Workspace Guard (Auto-Pause on switch)**, and manage the global hotkey (**`SUPER + ALT + 1`**).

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

What this script configures automatically:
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
   Configured in `~/.config/hypr/UserConfigs/WindowRules.conf`:
   ```ini
   windowrule = match:class ^(hypr-autoclicker)$, float on, size 540 760, center on
   ```
   When opened, it floats neatly in the center of your screen without disrupting your tiled windows.

2. **Responsive Tiling (SUPER + SPACE)**:
   If you tile the window or place it in a split with games or browsers, the UI features an elastic, scrollable container with mousewheel support. No buttons, sliders, or text fields will ever be clipped or cut off!

---

## ⌨️ 5. Global Keyboard Shortcut (`SUPER + ALT + 1`)

The global shortcut is registered in `~/.config/hypr/UserConfigs/UserKeybinds.conf`:
```ini
bindd = $mainMod ALT, 1, Toggle AutoClicker, exec, ~/.local/bin/hypr-autoclicker --toggle
```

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
  Left, Right, Middle button; Single, Double, Triple, or Hold down.
- **Repeat Limits & Start Delay**:
  Infinite vs exact count limit (e.g. 500 clicks), plus start countdown delay.
- **Configuration Profiles**:
  Save and load profiles (saved in `~/.config/hypr-autoclicker/profiles.json`).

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
