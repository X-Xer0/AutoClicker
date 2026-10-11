#!/usr/bin/env python3
"""
Core Engine for Hyprland/Wayland Mouse Auto Clicker.
Provides uinput virtual mouse control, Hyprland cursor management,
workspace isolation guard, and high-precision threaded click execution loops.
"""

import time
import subprocess
import threading
import os
import sys
import shutil
import json

try:
    import evdev
    from evdev import UInput, ecodes as e
except ImportError:
    evdev = None
    e = None


class HyprlandCursor:
    """Manages Wayland cursor position tracking, moving, and workspace querying under Hyprland."""

    @staticmethod
    def get_position():
        """
        Returns current mouse cursor position (x, y) using hyprctl cursorpos.
        Fallback to (0, 0) if hyprctl fails.
        """
        try:
            res = subprocess.check_output(["hyprctl", "cursorpos"], text=True, stderr=subprocess.DEVNULL)
            parts = res.strip().split(",")
            if len(parts) == 2:
                return int(parts[0].strip()), int(parts[1].strip())
        except Exception:
            pass
        return 0, 0

    @staticmethod
    def move_to(x, y):
        """Moves mouse cursor to exact screen coordinates (x, y) using hyprctl dispatch."""
        try:
            subprocess.run(
                ["hyprctl", "dispatch", "movecursor", str(x), str(y)],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                check=False
            )
        except Exception:
            pass

    @staticmethod
    def pick_coordinate():
        """
        Uses slurp to let the user select a coordinate interactively on screen.
        Returns (x, y) or None if cancelled.
        """
        try:
            res = subprocess.check_output(
                ["slurp", "-p", "-f", "%x,%y"],
                text=True,
                stderr=subprocess.DEVNULL
            ).strip()
            if "," in res:
                parts = res.split(",")
                return int(parts[0]), int(parts[1])
        except Exception:
            pass
        return None

    @staticmethod
    def get_active_workspace():
        """
        Returns the ID of the currently active workspace, or None on error.
        """
        try:
            res = subprocess.check_output(["hyprctl", "activeworkspace", "-j"], text=True, stderr=subprocess.DEVNULL)
            data = json.loads(res)
            return data.get("id")
        except Exception:
            return None


class UInputMouseManager:
    """Handles low-level uinput mouse button events with safe fallback handling."""

    BUTTON_MAP = {
        "left": getattr(e, "BTN_LEFT", 0x110) if e else 0x110,
        "right": getattr(e, "BTN_RIGHT", 0x111) if e else 0x111,
        "middle": getattr(e, "BTN_MIDDLE", 0x112) if e else 0x112
    }

    def __init__(self):
        self.device = None
        self.permission_error = False
        self.last_error = ""
        self._init_device()

    @staticmethod
    def is_uinput_writable():
        """Checks if /dev/uinput exists and is writable by current user."""
        return os.path.exists("/dev/uinput") and os.access("/dev/uinput", os.W_OK)

    def _init_device(self):
        if not evdev:
            self.last_error = "evdev python package not installed"
            return False

        if not self.is_uinput_writable():
            self.device = None
            self.permission_error = True
            self.last_error = "Permission denied on /dev/uinput"
            return False

        cap = {
            e.EV_KEY: [e.BTN_LEFT, e.BTN_RIGHT, e.BTN_MIDDLE],
            e.EV_REL: [e.REL_X, e.REL_Y]
        }
        try:
            if self.device:
                try:
                    self.device.close()
                except Exception:
                    pass
            self.device = UInput(cap, name="HyprAutoClicker Virtual Mouse")
            self.permission_error = False
            self.last_error = ""
            return True
        except PermissionError:
            self.device = None
            self.permission_error = True
            self.last_error = "Permission denied on /dev/uinput"
            return False
        except Exception as err:
            self.device = None
            self.last_error = str(err)
            return False

    def is_available(self):
        if not self.device:
            self._init_device()
        return self.device is not None

    def click(self, button="left", click_type="single"):
        """
        Executes mouse click(s) or hold action safely.
        click_type: 'single', 'double', 'triple', 'hold_down', 'release'
        """
        if not self.device:
            self._init_device()

        if self.device:
            btn_code = self.BUTTON_MAP.get(button.lower(), e.BTN_LEFT)

            if click_type == "hold_down":
                self.device.write(e.EV_KEY, btn_code, 1)
                self.device.syn()
                return True
            elif click_type == "release":
                self.device.write(e.EV_KEY, btn_code, 0)
                self.device.syn()
                return True

            clicks = 1
            if click_type == "double":
                clicks = 2
            elif click_type == "triple":
                clicks = 3

            for i in range(clicks):
                self.device.write(e.EV_KEY, btn_code, 1)
                self.device.syn()
                time.sleep(0.012)
                self.device.write(e.EV_KEY, btn_code, 0)
                self.device.syn()
                if i < clicks - 1:
                    time.sleep(0.03)
            return True

        # Fallback if uinput permissions are missing
        return self._try_fallback_click(button, click_type)

    def _try_fallback_click(self, button="left", click_type="single"):
        if shutil.which("ydotool"):
            return self._ydotool_click(button, click_type)
        if shutil.which("xdotool"):
            return self._xdotool_click(button, click_type)
        return False

    def _ydotool_click(self, button="left", click_type="single"):
        btn_flag = "0xC0" if button == "left" else ("0xC1" if button == "right" else "0xC2")
        clicks = 2 if click_type == "double" else (3 if click_type == "triple" else 1)
        try:
            for _ in range(clicks):
                subprocess.run(["ydotool", "click", btn_flag], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            return True
        except Exception:
            return False

    def _xdotool_click(self, button="left", click_type="single"):
        btn_num = "1" if button == "left" else ("3" if button == "right" else "2")
        clicks = 2 if click_type == "double" else (3 if click_type == "triple" else 1)
        try:
            for _ in range(clicks):
                subprocess.run(["xdotool", "click", btn_num], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            return True
        except Exception:
            return False

    def close(self):
        if self.device:
            try:
                self.device.close()
            except Exception:
                pass
            self.device = None


class AutoClickerEngine:
    """
    Multithreaded High-Precision Auto Clicker Loop.
    Supports fixed/dynamic coordinates, custom intervals, click counts,
    start delays, and workspace isolation guards.
    """

    def __init__(self, on_status_change=None):
        self.mouse = UInputMouseManager()
        self.running = False
        self.paused = False
        self.workspace_paused = False
        self._thread = None
        self.on_status_change = on_status_change

        # Configuration options
        self.interval_sec = 0.1  # Click interval in seconds (default 100ms)
        self.button = "left"  # left, right, middle
        self.click_type = "single"  # single, double, triple, hold_down
        self.location_mode = "current"  # 'current' or 'fixed'
        self.fixed_x = 0
        self.fixed_y = 0
        self.target_clicks = 0  # 0 for infinite, N for finite count
        self.start_delay = 0.0  # Initial delay before starting clicks
        self.target_workspace = "any"  # 'any' or workspace ID (e.g. 1, 2, 3...)

        self.clicks_performed = 0

    def start(self):
        """Starts auto clicker loop in background thread if not running."""
        if self.running:
            return False

        # Verify device or permissions before launching
        if not self.mouse.is_available():
            if self.on_status_change:
                self.on_status_change(False, "ERR: Missing /dev/uinput permission")
            notify_desktop("AutoClicker Error", "Permission denied on /dev/uinput! Run setup script.")
            return False

        self.running = True
        self.paused = False
        self.workspace_paused = False
        self.clicks_performed = 0
        self._thread = threading.Thread(target=self._run_loop, daemon=True)
        self._thread.start()
        if self.on_status_change:
            self.on_status_change(True, "Running")
        return True

    def stop(self):
        """Stops auto clicker loop."""
        if not self.running:
            return False
        self.running = False
        self.paused = False
        self.workspace_paused = False
        if self._thread and self._thread.is_alive():
            self._thread.join(timeout=1.0)
        if self.on_status_change:
            self.on_status_change(False, "Stopped")
        return True

    def toggle(self):
        """Toggles between start and stop."""
        if self.running:
            self.stop()
            return False
        else:
            return self.start()

    def _run_loop(self):
        # 1. Start Delay Countdown
        if self.start_delay > 0:
            delay_start = time.perf_counter()
            while self.running and (time.perf_counter() - delay_start < self.start_delay):
                time.sleep(0.05)

        # 2. Clicking loop
        next_click_time = time.perf_counter()

        while self.running:
            if self.paused:
                time.sleep(0.05)
                next_click_time = time.perf_counter()
                continue

            # Workspace Lock / Guard check
            if self.target_workspace and str(self.target_workspace).lower() != "any":
                active_ws = HyprlandCursor.get_active_workspace()
                if active_ws is not None and str(active_ws) != str(self.target_workspace):
                    # User switched to a different workspace! Pause clicking safely
                    if not self.workspace_paused:
                        self.workspace_paused = True
                        if self.on_status_change:
                            self.on_status_change(True, f"Paused (On Ws {active_ws})")
                    time.sleep(0.08)
                    next_click_time = time.perf_counter()
                    continue
                else:
                    if self.workspace_paused:
                        self.workspace_paused = False
                        if self.on_status_change:
                            self.on_status_change(True, "Running")

            # Position cursor if fixed coordinate mode
            if self.location_mode == "fixed":
                HyprlandCursor.move_to(self.fixed_x, self.fixed_y)

            # Perform click safely
            try:
                success = self.mouse.click(self.button, self.click_type)
                if success:
                    self.clicks_performed += 1
                else:
                    time.sleep(0.5)
            except Exception as e:
                print(f"Error during click: {e}")
                time.sleep(0.5)

            # Check target click count limit
            if self.target_clicks > 0 and self.clicks_performed >= self.target_clicks:
                self.running = False
                if self.on_status_change:
                    self.on_status_change(False, f"Completed ({self.clicks_performed} clicks)")
                break

            # High precision timing sleep
            next_click_time += self.interval_sec
            sleep_duration = next_click_time - time.perf_counter()

            if sleep_duration > 0.002:
                time.sleep(sleep_duration - 0.001)
            # Busy wait spin for sub-millisecond precision alignment
            while time.perf_counter() < next_click_time:
                pass


def notify_desktop(summary, message=""):
    """Sends desktop notification via notify-send if available."""
    try:
        subprocess.run(
            ["notify-send", "-a", "AutoClicker", "-i", "input-mouse", summary, message],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            check=False
        )
    except Exception:
        pass
