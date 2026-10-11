#!/usr/bin/env python3
"""
Command Line Interface & IPC Daemon for Hyprland Mouse Auto Clicker.
"""

import sys
import os
import argparse
import socket
import time
import json
import threading
from autoclicker_core import AutoClickerEngine, HyprlandCursor, notify_desktop

SOCKET_PATH = "/tmp/hypr-autoclicker.sock"


def parse_interval(interval_str):
    """
    Parses human-readable interval strings into seconds.
    Examples: '100ms' -> 0.1, '0.5s' -> 0.5, '10Hz' -> 0.1, '2m' -> 120.0
    """
    s = str(interval_str).strip().lower()
    if s.endswith("ms"):
        return float(s[:-2]) / 1000.0
    elif s.endswith("hz"):
        hz = float(s[:-2])
        return 1.0 / hz if hz > 0 else 0.1
    elif s.endswith("s"):
        return float(s[:-1])
    elif s.endswith("m"):
        return float(s[:-1]) * 60.0
    else:
        val = float(s)
        if val >= 10.0 and "." not in s:
            return val / 1000.0
        return val


class IPCServer:
    """IPC Server enabling hotkeys/CLI commands to talk to running AutoClicker instance."""

    def __init__(self, engine, on_cmd_callback=None):
        self.engine = engine
        self.on_cmd_callback = on_cmd_callback
        self.server_sock = None
        self.running = False
        self._last_toggle_time = 0.0

    def start(self):
        if os.path.exists(SOCKET_PATH):
            try:
                os.unlink(SOCKET_PATH)
            except OSError:
                pass

        try:
            self.server_sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
            self.server_sock.bind(SOCKET_PATH)
            self.server_sock.listen(5)
            self.running = True
            threading.Thread(target=self._listen_loop, daemon=True).start()
            return True
        except Exception as e:
            print(f"Warning: Failed to start IPC server: {e}")
            return False

    def _listen_loop(self):
        while self.running:
            try:
                conn, _ = self.server_sock.accept()
                data = conn.recv(1024).decode("utf-8").strip()
                if not data:
                    conn.close()
                    continue

                response = self._handle_command(data)
                conn.sendall(response.encode("utf-8"))
                conn.close()
            except Exception:
                break

    def _handle_command(self, cmd_str):
        try:
            req = json.loads(cmd_str)
            action = req.get("action")

            if action == "toggle":
                now = time.time()
                if now - self._last_toggle_time < 0.35:
                    return json.dumps({"status": "debounced", "running": self.engine.running})
                self._last_toggle_time = now

            # Allow custom callback to handle or override commands (e.g. GUI)
            if self.on_cmd_callback:
                cb_res = self.on_cmd_callback(action, req)
                if cb_res is not None:
                    return json.dumps(cb_res)

            if action == "toggle":
                state = self.engine.toggle()
                status_msg = "Started" if state else "Stopped"
                notify_desktop("AutoClicker", f"Status: {status_msg}")
                return json.dumps({"status": "ok", "running": state})

            elif action == "start":
                self.engine.start()
                notify_desktop("AutoClicker", "Started")
                return json.dumps({"status": "ok", "running": True})

            elif action == "stop":
                self.engine.stop()
                notify_desktop("AutoClicker", "Stopped")
                return json.dumps({"status": "ok", "running": False})

            elif action == "status":
                return json.dumps({
                    "status": "ok",
                    "running": self.engine.running,
                    "clicks": self.engine.clicks_performed,
                    "interval": self.engine.interval_sec,
                    "button": self.engine.button,
                    "location_mode": self.engine.location_mode,
                    "fixed_x": self.engine.fixed_x,
                    "fixed_y": self.engine.fixed_y,
                    "target_workspace": self.engine.target_workspace
                })

            elif action == "config":
                if "interval" in req:
                    self.engine.interval_sec = req["interval"]
                if "button" in req:
                    self.engine.button = req["button"]
                if "click_type" in req:
                    self.engine.click_type = req["click_type"]
                if "location_mode" in req:
                    self.engine.location_mode = req["location_mode"]
                if "fixed_x" in req:
                    self.engine.fixed_x = req["fixed_x"]
                if "fixed_y" in req:
                    self.engine.fixed_y = req["fixed_y"]
                if "target_clicks" in req:
                    self.engine.target_clicks = req["target_clicks"]
                if "start_delay" in req:
                    self.engine.start_delay = req["start_delay"]
                if "target_workspace" in req:
                    self.engine.target_workspace = req["target_workspace"]
                return json.dumps({"status": "ok"})

        except Exception as e:
            return json.dumps({"status": "error", "message": str(e)})

        return json.dumps({"status": "unknown_command"})

    def stop(self):
        self.running = False
        if self.server_sock:
            try:
                self.server_sock.close()
            except Exception:
                pass
            self.server_sock = None
        if os.path.exists(SOCKET_PATH):
            try:
                os.unlink(SOCKET_PATH)
            except OSError:
                pass


def send_ipc_command(payload):
    """Sends command payload dictionary to running daemon IPC socket."""
    if not os.path.exists(SOCKET_PATH):
        return None
    try:
        client = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        client.settimeout(1.0)
        client.connect(SOCKET_PATH)
        client.sendall(json.dumps(payload).encode("utf-8"))
        res = client.recv(4096).decode("utf-8")
        client.close()
        return json.loads(res)
    except Exception:
        # Socket might be stale
        if os.path.exists(SOCKET_PATH):
            try:
                os.unlink(SOCKET_PATH)
            except OSError:
                pass
        return None


def run_cli():
    parser = argparse.ArgumentParser(
        description="Hyprland Wayland Mouse Auto Clicker CLI",
        formatter_class=argparse.RawDescriptionHelpFormatter,
        epilog="""Examples:
  hypr-autoclicker --toggle                       # Toggle start/stop via global shortcut
  hypr-autoclicker -i 50ms -b right               # Start 50ms interval right-clicker
  hypr-autoclicker -i 20Hz -l 960,540 -c 100       # Click 100 times at (960,540) at 20Hz
  hypr-autoclicker --pick                         # Visually pick screen coordinate with slurp
  hypr-autoclicker --coordinates                  # Live track cursor coordinates in terminal
  hypr-autoclicker --gui                          # Launch graphical interface
"""
    )

    parser.add_argument("-i", "--interval", type=str, default="100ms",
                        help="Click interval (e.g. '100ms', '0.5s', '10Hz', '2m') [default: 100ms]")
    parser.add_argument("-b", "--button", choices=["left", "right", "middle"], default="left",
                        help="Mouse button to click [default: left]")
    parser.add_argument("-t", "--click-type", choices=["single", "double", "triple", "hold_down"], default="single",
                        help="Click action type [default: single]")
    parser.add_argument("-l", "--location", type=str, default="current",
                        help="Location mode: 'current' or 'X,Y' coordinates (e.g. '960,540') [default: current]")
    parser.add_argument("-c", "--count", type=int, default=0,
                        help="Number of clicks to perform (0 for infinite) [default: 0]")
    parser.add_argument("-d", "--delay", type=float, default=0.0,
                        help="Start delay countdown in seconds [default: 0.0]")
    parser.add_argument("-w", "--workspace", type=str, default="any",
                        help="Lock clicks to specific workspace ID (e.g. '1', '2', or 'any') [default: any]")

    parser.add_argument("--toggle", action="store_true", help="Toggle start/stop on running instance, or open GUI")
    parser.add_argument("--start", action="store_true", help="Start auto clicker daemon")
    parser.add_argument("--stop", action="store_true", help="Stop running auto clicker daemon")
    parser.add_argument("--status", action="store_true", help="Print running daemon status")
    parser.add_argument("--pick", action="store_true", help="Interactively select screen coordinate using slurp")
    parser.add_argument("--coordinates", action="store_true", help="Live display mouse cursor position in terminal")
    parser.add_argument("--gui", action="store_true", help="Launch Graphical Interface (GUI)")

    args = parser.parse_args()

    # 1. Interactive Picker Flag
    if args.pick:
        print("Click anywhere on screen to select coordinate...")
        coord = HyprlandCursor.pick_coordinate()
        if coord:
            print(f"Selected Screen Coordinate: X={coord[0]}, Y={coord[1]}")
            print(f"Usage Flag: -l {coord[0]},{coord[1]}")
        else:
            print("Selection cancelled.")
        return

    # 2. Live Coordinates Flag
    if args.coordinates:
        print("Live Mouse Coordinate Tracker (Press Ctrl+C to stop)...")
        try:
            while True:
                x, y = HyprlandCursor.get_position()
                sys.stdout.write(f"\rCursor Position: X = {x:<5} | Y = {y:<5}")
                sys.stdout.flush()
                time.sleep(0.05)
        except KeyboardInterrupt:
            print("\nStopped coordinate tracker.")
        return

    # 3. Launch GUI if --gui flag given
    if args.gui:
        from autoclicker_gui import launch_gui
        launch_gui()
        return

    # 4. Handle IPC status/start/stop/toggle if daemon/GUI is running
    res = send_ipc_command({"action": "status"})
    daemon_running = (res is not None)

    if args.toggle:
        lock_file = "/tmp/hypr-autoclicker-toggle.lock"
        now = time.time()
        if os.path.exists(lock_file):
            try:
                with open(lock_file, "r") as f:
                    last_time = float(f.read().strip())
                if now - last_time < 0.35:
                    return
            except Exception:
                pass
        try:
            with open(lock_file, "w") as f:
                f.write(str(now))
        except Exception:
            pass

        if daemon_running:
            res = send_ipc_command({"action": "toggle"})
            status_text = "Started" if (res and res.get("running")) else "Stopped"
            print(f"AutoClicker state toggled: {status_text}")
        else:
            # If no running instance, launch GUI so user has visual interface
            from autoclicker_gui import launch_gui
            launch_gui()
        return

    if args.start:
        if daemon_running:
            _update_daemon_config(args)
            send_ipc_command({"action": "start"})
            print("AutoClicker started on running instance.")
        else:
            _start_standalone_cli(args)
        return

    if args.stop:
        if daemon_running:
            send_ipc_command({"action": "stop"})
            print("AutoClicker stopped.")
        else:
            print("AutoClicker is not currently running.")
        return

    if args.status:
        if daemon_running:
            print(json.dumps(res, indent=2))
        else:
            print("AutoClicker daemon is currently offline.")
        return

    # If launched with specific click flags in terminal, start CLI standalone
    _start_standalone_cli(args)


def _update_daemon_config(args):
    interval_sec = parse_interval(args.interval)
    payload = {
        "action": "config",
        "interval": interval_sec,
        "button": args.button,
        "click_type": args.click_type,
        "target_clicks": args.count,
        "start_delay": args.delay,
        "target_workspace": args.workspace
    }
    if "," in args.location:
        parts = args.location.split(",")
        payload["location_mode"] = "fixed"
        payload["fixed_x"] = int(parts[0])
        payload["fixed_y"] = int(parts[1])
    else:
        payload["location_mode"] = "current"

    send_ipc_command(payload)


def _start_standalone_cli(args):
    engine = AutoClickerEngine(on_status_change=lambda running, msg: print(f"[{'RUNNING' if running else 'STOPPED'}] {msg}"))

    interval_sec = parse_interval(args.interval)
    engine.interval_sec = interval_sec
    engine.button = args.button
    engine.click_type = args.click_type
    engine.target_clicks = args.count
    engine.start_delay = args.delay
    engine.target_workspace = args.workspace

    if "," in args.location:
        parts = args.location.split(",")
        engine.location_mode = "fixed"
        engine.fixed_x = int(parts[0])
        engine.fixed_y = int(parts[1])
    else:
        engine.location_mode = "current"

    ipc = IPCServer(engine)
    ipc.start()

    print("=" * 60)
    print("  Hyprland Mouse Auto Clicker (CLI)")
    print(f"  Interval     : {interval_sec * 1000:.1f} ms ({1/interval_sec:.1f} Hz)")
    print(f"  Button       : {engine.button.upper()} ({engine.click_type})")
    print(f"  Location     : {engine.location_mode.upper()} " + (f"({engine.fixed_x}, {engine.fixed_y})" if engine.location_mode == "fixed" else ""))
    print(f"  Workspace    : {str(engine.target_workspace).upper()}")
    print(f"  Target Clicks: {'INFINITE' if engine.target_clicks == 0 else engine.target_clicks}")
    print(f"  Start Delay  : {engine.start_delay}s")
    print("=" * 60)
    print("Press Ctrl+C to exit CLI.")

    started = engine.start()
    if started:
        notify_desktop("AutoClicker Started", f"Interval: {interval_sec * 1000:.0f}ms | Button: {engine.button}")
    else:
        print("⚠️ Could not start clicking. Check /dev/uinput permissions.")

    try:
        while engine.running or ipc.running:
            time.sleep(0.2)
    except KeyboardInterrupt:
        print("\nStopping AutoClicker...")
        engine.stop()
        ipc.stop()
        notify_desktop("AutoClicker Stopped")


if __name__ == "__main__":
    run_cli()
