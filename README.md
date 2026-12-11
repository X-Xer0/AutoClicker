# ⚡ Hyprland Mouse Auto Clicker (`hypr-autoclicker`)

A high-performance, Wayland-native mouse auto-clicker built specifically for **Linux / Hyprland** with both **GUI** and **CLI** interfaces, **Workspace Guard (auto-pause on desktop switch)**, custom CPS presets, interactive screen coordinate pickers, and global keyboard shortcuts. Written in Rust as a single binary with no runtime dependencies beyond system tools (`hyprctl`/`slurp` fallbacks and `notify-send`).

![Hyprland Auto Clicker Icon](assets/hypr-autoclicker.svg)

---

## 🌟 Key Features

- **Wayland-Native Performance**: Zero-latency hardware-level click emulation via Linux `/dev/uinput`. The click loop parks on a deadline instead of busy-spinning, workspace state comes from Hyprland socket events (no per-click process spawns), and fixed coordinates move via the Hyprland IPC socket — including the Lua `eval` dispatch used by Hyprland ≥ 0.57, where the classic `hyprctl dispatch movecursor` syntax no longer works.
- **Dual Interface**:
  - **Modern GUI**: Catppuccin Mocha aesthetic matching modern Wayland desktop themes.
  - **Powerful CLI**: Full command-line flags and IPC daemon for scripting and terminal control.
- **🔒 Workspace Guard (Smart Auto-Pause)**: Lock clicks to a specific virtual desktop (`Workspace 1`, `Workspace 2`, etc.). When you switch workspaces, clicking automatically pauses so it never touches your active screen, and resumes instantly when you return.
- **⚡ Quick CPS Presets**: Instant one-click speed presets (`500 CPS`, `100 CPS`, `50 CPS`, `20 CPS`, `10 CPS`, `1 CPS`).
- **Synchronized Speed Controls**: Drag the fine slider or enter exact interval values in `ms`, `sec`, or `Hz (Clicks/sec)`.
- **🎯 Interactive Coordinate Picker**: Select target coordinates visually anywhere on screen using `slurp`.
- **🖱️ Complete Button & Action Support**: Left, Right, or Middle click; Single, Double, Triple, or Hold down action. Hold is always released safely on stop, completion, or workspace pause.
- **🔄 Repeat Limits & Start Delay**: Infinite repeat or exact click count limits with start delay countdown.
- **⌨️ Global Keyboard Shortcut**: Toggle auto-clicking on/off anywhere in Hyprland with `SUPER + ALT + 1` (with built-in debounce protection).
- **💾 Configuration Profiles**: Save and load custom profiles for gaming, AFK farming, and automation.
- **🪟 Hyprland Tiling Compatibility**: Opens as a centered floating window (`540x760`) by default, with an elastic scrollable layout that reflows smoothly when tiled (`SUPER + SPACE`).
- **🔐 Hardened IPC**: The control socket lives in `$XDG_RUNTIME_DIR` with mode `0600`, every connection must come from your own UID, and all config input is validated before it reaches the click engine.

---

## 🚀 Quick Start & Installation

### 1. Clone, Build & Setup
```bash
git clone git@github.com:X-Xer0/AutoClicker.git
cd AutoClicker
./setup.sh        # cargo build --release --locked, installs to ~/.local/bin
```
Requires a Rust toolchain (`sudo pacman -S rust` on Arch, or [rustup](https://rustup.rs)).

### 2. Configure Permanent Reboot Permissions (Run Once)
To ensure `/dev/uinput` permissions remain active across system reboots:
```bash
sudo ./setup_permanent_permissions.sh
```
*(Or click the **"⚡ Fix Permanently"** button directly inside the GUI).*

---

## 🖥️ Running the Application

### App Launcher (Rofi / Wofi)
Press **`Win + D`** and search for **`Hyprland Auto Clicker`**.

### Terminal (GUI Mode)
```bash
hypr-autoclicker
```

### Terminal (CLI Mode)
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

---

## ⌨️ Default Keybinding

Legacy `.conf` configs (`~/.config/hypr/UserConfigs/UserKeybinds.conf`):
```ini
bindd = $mainMod ALT, 1, Toggle AutoClicker, exec, ~/.local/bin/hypr-autoclicker --toggle
```

Current Lua configs (`~/.config/hypr/UserConfigs/user_keybinds.lua`):
```lua
bind("SUPER ALT", "1", exec_cmd("~/.local/bin/hypr-autoclicker --toggle"), { description = "Toggle AutoClicker" })
```

`./setup.sh` registers whichever form your Hyprland config uses, inside a marked managed block (with a backup of your config file).

- **When GUI is open**: Toggles clicking on/off using the visible GUI settings.
- **When GUI is closed**: Immediately launches the GUI window.

---

## 📖 Full Documentation

For comprehensive details on configuration files, profile storage, and troubleshooting, refer to [USER_GUIDE.md](USER_GUIDE.md).

---

## 📜 License
MIT License. Open source and free to use.
