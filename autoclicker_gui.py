#!/usr/bin/env python3
"""
Modern Graphical User Interface (GUI) for Hyprland Wayland Mouse Auto Clicker.
Features:
- Responsive layout with scrollable canvas for perfect Hyprland tiling compatibility
- Catppuccin Mocha aesthetic matching JaKooLit Wayland dotfiles
- Real-time cursor coordinates and interactive slurp picker
- Quick CPS preset pills (500, 100, 50, 20, 10, 1 CPS)
- Live /dev/uinput permission detection with one-click pkexec permanent fix
- Synchronized slider + entry frequency controls
- Full IPC integration for SUPER + ALT + 1 global hotkey
"""

import sys
import os
import json
import time
import threading
import subprocess
import tkinter as tk
from tkinter import ttk, messagebox

from autoclicker_core import AutoClickerEngine, HyprlandCursor, UInputMouseManager, notify_desktop
from autoclicker_cli import IPCServer

PROFILES_DIR = os.path.expanduser("~/.config/hypr-autoclicker")
PROFILES_FILE = os.path.join(PROFILES_DIR, "profiles.json")
SETUP_SCRIPT = os.path.join(os.path.dirname(os.path.realpath(__file__)), "setup_permanent_permissions.sh")


class ResponsiveAutoClickerGUI:
    def __init__(self, root):
        self.root = root
        self.root.title("Hyprland Auto Clicker")
        self.root.geometry("540x760")
        self.root.minsize(440, 500)
        self.root.configure(bg="#1e1e2e")

        # Core Engine & IPC
        self.engine = AutoClickerEngine(on_status_change=self._on_engine_status_change)
        self.ipc_server = IPCServer(self.engine, on_cmd_callback=self._handle_ipc_cmd)
        self.ipc_server.start()

        # State tracking
        self.uinput_ok = UInputMouseManager.is_uinput_writable()
        self._updating_widgets = False

        self._init_theme_styles()
        self._build_responsive_scroller()
        self._build_content(self.scroll_content)
        self._load_profiles_data()
        self._start_live_coordinate_tracker()
        self._start_permission_monitor()

    def _init_theme_styles(self):
        self.style = ttk.Style()
        self.style.theme_use("clam")

        # Catppuccin Mocha Palette
        self.c_base = "#1e1e2e"
        self.c_mantle = "#181825"
        self.c_crust = "#11111b"
        self.c_surface = "#313244"
        self.c_surface1 = "#45475a"
        self.c_text = "#cdd6f4"
        self.c_subtext = "#a6adc8"
        self.c_blue = "#89b4fa"
        self.c_green = "#a6e3a1"
        self.c_red = "#f38ba8"
        self.c_peach = "#fab387"
        self.c_mauve = "#cba6f7"

        self.style.configure(".", background=self.c_base, foreground=self.c_text, font=("Inter", 10))
        self.style.configure("Card.TFrame", background=self.c_mantle, relief="flat", borderwidth=0)
        self.style.configure("Header.TLabel", font=("Inter", 15, "bold"), background=self.c_base, foreground=self.c_text)
        self.style.configure("CardTitle.TLabel", font=("Inter", 11, "bold"), background=self.c_mantle, foreground=self.c_blue)
        self.style.configure("CardText.TLabel", background=self.c_mantle, foreground=self.c_text, font=("Inter", 10))
        self.style.configure("CardMuted.TLabel", background=self.c_mantle, foreground=self.c_subtext, font=("Inter", 9))
        self.style.configure("Card.TRadiobutton", background=self.c_mantle, foreground=self.c_text, font=("Inter", 10))
        self.style.configure("Card.TCheckbutton", background=self.c_mantle, foreground=self.c_text, font=("Inter", 10))

    def _build_responsive_scroller(self):
        """Builds a canvas container so GUI resizes gracefully in Hyprland tiling splits."""
        self.canvas = tk.Canvas(self.root, bg=self.c_base, highlightthickness=0, bd=0)
        self.v_scrollbar = ttk.Scrollbar(self.root, orient="vertical", command=self.canvas.yview)
        self.scroll_content = ttk.Frame(self.canvas, padding="14 14 14 14")

        self.scroll_content.bind(
            "<Configure>",
            lambda e: self.canvas.configure(scrollregion=self.canvas.bbox("all"))
        )

        self.canvas_window = self.canvas.create_window((0, 0), window=self.scroll_content, anchor="nw")
        self.canvas.configure(xscrollcommand=None, yscrollcommand=self.v_scrollbar.set)

        # Handle canvas width resize
        self.canvas.bind(
            "<Configure>",
            lambda e: self.canvas.itemconfig(self.canvas_window, width=e.width)
        )

        # Mousewheel scrolling
        def _on_mousewheel(event):
            self.canvas.yview_scroll(int(-1 * (event.delta / 120)), "units")
        self.root.bind_all("<Button-4>", lambda e: self.canvas.yview_scroll(-1, "units"))
        self.root.bind_all("<Button-5>", lambda e: self.canvas.yview_scroll(1, "units"))

        self.canvas.pack(side="left", fill="both", expand=True)
        self.v_scrollbar.pack(side="right", fill="y")

    def _build_content(self, parent):
        # 1. Header with Title & Status Badge
        hdr_frame = tk.Frame(parent, bg=self.c_base)
        hdr_frame.pack(fill="x", pady=(0, 10))

        title_lbl = tk.Label(
            hdr_frame, text="⚡ HYPRLAND AUTO CLICKER",
            font=("Inter", 15, "bold"), fg=self.c_text, bg=self.c_base
        )
        title_lbl.pack(side="left")

        self.status_badge = tk.Label(
            hdr_frame, text=" READY ", bg=self.c_surface, fg=self.c_text,
            font=("Inter", 10, "bold"), padx=12, pady=4, relief="flat"
        )
        self.status_badge.pack(side="right")

        # 2. Permission Banner (Alert when /dev/uinput is not writable)
        self.perm_frame = tk.Frame(parent, bg="#3b2d35", padx=10, pady=8, highlightbackground=self.c_red, highlightthickness=1)
        self.perm_lbl = tk.Label(
            self.perm_frame,
            text="⚠️ /dev/uinput permissions missing. Clicks will not fire.",
            font=("Inter", 9, "bold"), fg=self.c_red, bg="#3b2d35"
        )
        self.perm_lbl.pack(side="left", fill="x", expand=True)

        self.perm_fix_btn = tk.Button(
            self.perm_frame, text="⚡ Fix Permanently",
            font=("Inter", 9, "bold"), bg=self.c_peach, fg=self.c_crust,
            activebackground=self.c_red, relief="flat", padx=8, pady=2,
            command=self._on_fix_permissions_clicked
        )
        self.perm_fix_btn.pack(side="right")
        self._update_permission_ui()

        # 3. Location & Cursor Card
        loc_card = ttk.Frame(parent, style="Card.TFrame", padding="12")
        loc_card.pack(fill="x", pady=6)

        loc_top = tk.Frame(loc_card, bg=self.c_mantle)
        loc_top.pack(fill="x", pady=(0, 6))

        ttk.Label(loc_top, text="📍 Click Location", style="CardTitle.TLabel").pack(side="left")

        self.coord_live_lbl = tk.Label(
            loc_top, text="Cursor: X=--- | Y=---",
            font=("Inter", 9, "bold"), fg=self.c_subtext, bg=self.c_surface, padx=8, pady=2
        )
        self.coord_live_lbl.pack(side="right")

        # Radio mode buttons
        self.loc_mode_var = tk.StringVar(value="current")
        mode_frame = tk.Frame(loc_card, bg=self.c_mantle)
        mode_frame.pack(fill="x", pady=4)

        rb_curr = ttk.Radiobutton(mode_frame, text="Follow Current Mouse Cursor", variable=self.loc_mode_var, value="current", style="Card.TRadiobutton")
        rb_curr.pack(anchor="w", pady=2)

        fixed_row = tk.Frame(mode_frame, bg=self.c_mantle)
        fixed_row.pack(fill="x", pady=2)

        rb_fixed = ttk.Radiobutton(fixed_row, text="Fixed Screen Coordinates:", variable=self.loc_mode_var, value="fixed", style="Card.TRadiobutton")
        rb_fixed.pack(side="left")

        tk.Label(fixed_row, text="X:", bg=self.c_mantle, fg=self.c_text).pack(side="left", padx=(8, 2))
        self.entry_x = tk.Entry(fixed_row, width=5, bg="#11111b", fg=self.c_text, insertbackground=self.c_text, relief="solid", bd=1)
        self.entry_x.insert(0, "960")
        self.entry_x.pack(side="left")

        tk.Label(fixed_row, text="Y:", bg=self.c_mantle, fg=self.c_text).pack(side="left", padx=(8, 2))
        self.entry_y = tk.Entry(fixed_row, width=5, bg="#11111b", fg=self.c_text, insertbackground=self.c_text, relief="solid", bd=1)
        self.entry_y.insert(0, "540")
        self.entry_y.pack(side="left")

        self.pick_btn = tk.Button(
            fixed_row, text="🎯 Pick (slurp)", bg=self.c_blue, fg=self.c_crust,
            font=("Inter", 9, "bold"), activebackground="#b4befe", command=self._on_pick_coordinate, relief="flat", padx=8, pady=2
        )
        self.pick_btn.pack(side="right", padx=(6, 0))

        # 3.5. Workspace Guard Card
        ws_card = ttk.Frame(parent, style="Card.TFrame", padding="12")
        ws_card.pack(fill="x", pady=6)

        ws_top = tk.Frame(ws_card, bg=self.c_mantle)
        ws_top.pack(fill="x", pady=(0, 4))
        ttk.Label(ws_top, text="🔒 Workspace Guard (Auto-Pause on Switch)", style="CardTitle.TLabel").pack(side="left")

        ws_row = tk.Frame(ws_card, bg=self.c_mantle)
        ws_row.pack(fill="x", pady=2)

        tk.Label(ws_row, text="Active On:", bg=self.c_mantle, fg=self.c_text).pack(side="left")

        self.ws_lock_var = tk.StringVar(value="All Workspaces (Any)")
        ws_options = ["All Workspaces (Any)"] + [f"Workspace {i}" for i in range(1, 11)]
        self.ws_combobox = ttk.Combobox(ws_row, textvariable=self.ws_lock_var, values=ws_options, width=20, state="readonly")
        self.ws_combobox.pack(side="left", padx=6)

        self.ws_lock_btn = tk.Button(
            ws_row, text="📌 Current Ws", bg=self.c_mauve, fg=self.c_crust,
            font=("Inter", 9, "bold"), activebackground="#d0bdf4", command=self._on_lock_current_workspace, relief="flat", padx=8, pady=2
        )
        self.ws_lock_btn.pack(side="left", padx=2)

        tk.Label(
            ws_card, text="Automatically pauses clicks when you switch to another virtual desktop.",
            bg=self.c_mantle, fg=self.c_subtext, font=("Inter", 9, "italic")
        ).pack(anchor="w", pady=(4, 0))

        # 4. Click Speed & Presets Card
        speed_card = ttk.Frame(parent, style="Card.TFrame", padding="12")
        speed_card.pack(fill="x", pady=6)

        ttk.Label(speed_card, text="⏱️ Click Frequency & Speed", style="CardTitle.TLabel").pack(anchor="w", pady=(0, 6))

        # Quick CPS Presets
        preset_pills = tk.Frame(speed_card, bg=self.c_mantle)
        preset_pills.pack(fill="x", pady=(0, 8))

        presets = [("500 CPS", 2), ("100 CPS", 10), ("50 CPS", 20), ("20 CPS", 50), ("10 CPS", 100), ("1 CPS", 1000)]
        for label, ms in presets:
            btn = tk.Button(
                preset_pills, text=label, font=("Inter", 8, "bold"),
                bg=self.c_surface, fg=self.c_text, activebackground=self.c_blue, activeforeground=self.c_crust,
                relief="flat", padx=6, pady=2,
                command=lambda val=ms: self._apply_quick_preset(val)
            )
            btn.pack(side="left", padx=(0, 4), expand=True, fill="x")

        # Custom entry & slider
        ctrl_row = tk.Frame(speed_card, bg=self.c_mantle)
        ctrl_row.pack(fill="x", pady=4)

        tk.Label(ctrl_row, text="Interval:", bg=self.c_mantle, fg=self.c_text).pack(side="left")
        self.entry_interval = tk.Entry(ctrl_row, width=7, bg="#11111b", fg=self.c_text, insertbackground=self.c_text, relief="solid", bd=1)
        self.entry_interval.insert(0, "100")
        self.entry_interval.pack(side="left", padx=6)
        self.entry_interval.bind("<KeyRelease>", self._on_entry_interval_changed)

        self.unit_var = tk.StringVar(value="ms")
        unit_cb = ttk.Combobox(ctrl_row, textvariable=self.unit_var, values=["ms", "sec", "Hz (Clicks/sec)"], width=13, state="readonly")
        unit_cb.pack(side="left")
        unit_cb.bind("<<ComboboxSelected>>", self._on_unit_changed)

        self.cps_display_lbl = tk.Label(ctrl_row, text="(10.0 Clicks/sec)", bg=self.c_mantle, fg=self.c_subtext, font=("Inter", 9))
        self.cps_display_lbl.pack(side="right")

        # Fine slider
        self.speed_slider = tk.Scale(
            speed_card, from_=1, to=1000, orient="horizontal",
            bg=self.c_mantle, fg=self.c_text, highlightthickness=0,
            troughcolor=self.c_surface, activebackground=self.c_blue,
            showvalue=0, command=self._on_slider_changed
        )
        self.speed_slider.set(100)
        self.speed_slider.pack(fill="x", pady=(4, 0))

        # 5. Mouse Button & Click Action Card
        act_card = ttk.Frame(parent, style="Card.TFrame", padding="12")
        act_card.pack(fill="x", pady=6)

        ttk.Label(act_card, text="🖱️ Mouse Button & Action", style="CardTitle.TLabel").pack(anchor="w", pady=(0, 6))

        btn_row = tk.Frame(act_card, bg=self.c_mantle)
        btn_row.pack(fill="x", pady=2)
        tk.Label(btn_row, text="Button:", bg=self.c_mantle, fg=self.c_text, width=8, anchor="w").pack(side="left")
        self.btn_var = tk.StringVar(value="left")
        for b_name in ["left", "right", "middle"]:
            ttk.Radiobutton(btn_row, text=b_name.capitalize(), variable=self.btn_var, value=b_name, style="Card.TRadiobutton").pack(side="left", padx=6)

        type_row = tk.Frame(act_card, bg=self.c_mantle)
        type_row.pack(fill="x", pady=(6, 2))
        tk.Label(type_row, text="Action:", bg=self.c_mantle, fg=self.c_text, width=8, anchor="w").pack(side="left")
        self.action_var = tk.StringVar(value="single")
        for a_name in ["single", "double", "triple", "hold_down"]:
            display_name = "Hold" if a_name == "hold_down" else a_name.capitalize()
            ttk.Radiobutton(type_row, text=display_name, variable=self.action_var, value=a_name, style="Card.TRadiobutton").pack(side="left", padx=6)

        # 6. Repeat Options & Start Delay Card
        rep_card = ttk.Frame(parent, style="Card.TFrame", padding="12")
        rep_card.pack(fill="x", pady=6)

        ttk.Label(rep_card, text="🔄 Repeat Count & Start Delay", style="CardTitle.TLabel").pack(anchor="w", pady=(0, 6))

        rep_row = tk.Frame(rep_card, bg=self.c_mantle)
        rep_row.pack(fill="x", pady=2)

        self.repeat_mode_var = tk.StringVar(value="infinite")
        ttk.Radiobutton(rep_row, text="Infinite (Until Stopped)", variable=self.repeat_mode_var, value="infinite", style="Card.TRadiobutton").pack(side="left")
        ttk.Radiobutton(rep_row, text="Repeat Count:", variable=self.repeat_mode_var, value="count", style="Card.TRadiobutton").pack(side="left", padx=(12, 4))

        self.entry_count = tk.Entry(rep_row, width=7, bg="#11111b", fg=self.c_text, insertbackground=self.c_text, relief="solid", bd=1)
        self.entry_count.insert(0, "100")
        self.entry_count.pack(side="left")

        del_row = tk.Frame(rep_card, bg=self.c_mantle)
        del_row.pack(fill="x", pady=(6, 2))
        tk.Label(del_row, text="Start Delay (sec):", bg=self.c_mantle, fg=self.c_text).pack(side="left")
        self.entry_delay = tk.Entry(del_row, width=5, bg="#11111b", fg=self.c_text, insertbackground=self.c_text, relief="solid", bd=1)
        self.entry_delay.insert(0, "0.0")
        self.entry_delay.pack(side="left", padx=6)

        # 7. Preset Profiles Card
        prof_card = ttk.Frame(parent, style="Card.TFrame", padding="12")
        prof_card.pack(fill="x", pady=6)

        ttk.Label(prof_card, text="💾 Configuration Profiles", style="CardTitle.TLabel").pack(anchor="w", pady=(0, 6))

        prof_row = tk.Frame(prof_card, bg=self.c_mantle)
        prof_row.pack(fill="x")

        self.preset_cb = ttk.Combobox(prof_row, width=18, state="readonly")
        self.preset_cb.pack(side="left", fill="x", expand=True)

        tk.Button(
            prof_row, text="Load", bg=self.c_blue, fg=self.c_crust,
            font=("Inter", 9, "bold"), command=self._on_load_preset, relief="flat", padx=8
        ).pack(side="left", padx=(6, 2))

        tk.Button(
            prof_row, text="Save", bg=self.c_green, fg=self.c_crust,
            font=("Inter", 9, "bold"), command=self._on_save_preset, relief="flat", padx=8
        ).pack(side="left", padx=2)

        # 8. Main Start / Stop Buttons
        ctl_frame = tk.Frame(parent, bg=self.c_base)
        ctl_frame.pack(fill="x", pady=(10, 4))

        self.start_btn = tk.Button(
            ctl_frame, text="▶ START CLICKER", bg=self.c_green, fg=self.c_crust,
            font=("Inter", 12, "bold"), activebackground="#86d47f", relief="flat", pady=10,
            command=self._on_start_click
        )
        self.start_btn.pack(side="left", fill="x", expand=True, padx=(0, 6))

        self.stop_btn = tk.Button(
            ctl_frame, text="⏹ STOP CLICKER", bg=self.c_red, fg=self.c_crust,
            font=("Inter", 12, "bold"), activebackground="#e87392", relief="flat", pady=10,
            command=self._on_stop_click
        )
        self.stop_btn.pack(side="right", fill="x", expand=True, padx=(6, 0))

        # 9. Global Hotkey Footer Pill
        hotkey_box = tk.Frame(parent, bg=self.c_mantle, padx=10, pady=8)
        hotkey_box.pack(fill="x", pady=(10, 0))

        tk.Label(
            hotkey_box, text="⚡ Global Hotkey: SUPER + ALT + 1",
            font=("Inter", 10, "bold"), fg=self.c_mauve, bg=self.c_mantle
        ).pack(side="left")

        tk.Label(
            hotkey_box, text="(Works in all apps)",
            font=("Inter", 9, "italic"), fg=self.c_subtext, bg=self.c_mantle
        ).pack(side="right")

    # --- Live Tracking & Monitoring ---

    def _start_live_coordinate_tracker(self):
        def _update():
            x, y = HyprlandCursor.get_position()
            self.coord_live_lbl.config(text=f"Cursor: X={x:<4} | Y={y:<4}")
            self.root.after(100, _update)
        _update()

    def _start_permission_monitor(self):
        def _check():
            writable = UInputMouseManager.is_uinput_writable()
            if writable != self.uinput_ok:
                self.uinput_ok = writable
                self._update_permission_ui()
            self.root.after(2000, _check)
        _check()

    def _update_permission_ui(self):
        if self.uinput_ok:
            self.perm_frame.pack_forget()
        else:
            self.perm_frame.pack(fill="x", pady=(0, 8), before=self.scroll_content.winfo_children()[1])

    def _on_fix_permissions_clicked(self):
        """Runs the permanent permissions setup script via pkexec."""
        if not os.path.exists(SETUP_SCRIPT):
            messagebox.showerror("Error", f"Setup script not found: {SETUP_SCRIPT}")
            return

        def _worker():
            try:
                cmd = ["pkexec", SETUP_SCRIPT]
                subprocess.run(cmd, check=True)
                self.root.after(0, lambda: messagebox.showinfo(
                    "Permissions Fixed",
                    "✅ Permanent /dev/uinput permissions have been applied!\n"
                    "Clicks are now enabled across reboots."
                ))
            except Exception as e:
                self.root.after(0, lambda: messagebox.showwarning(
                    "Setup Notice",
                    f"Authentication cancelled or failed: {e}\n\n"
                    "You can also run in terminal:\n"
                    f"sudo {SETUP_SCRIPT}"
                ))
        threading.Thread(target=_worker, daemon=True).start()

    # --- Presets & Synchronization ---

    def _apply_quick_preset(self, ms_val):
        self._updating_widgets = True
        self.unit_var.set("ms")
        self.entry_interval.delete(0, tk.END)
        self.entry_interval.insert(0, str(ms_val))
        self.speed_slider.set(ms_val)
        cps = 1000.0 / ms_val if ms_val > 0 else 0
        self.cps_display_lbl.config(text=f"({cps:.1f} Clicks/sec)")
        self._updating_widgets = False

    def _on_slider_changed(self, val):
        if self._updating_widgets:
            return
        self._updating_widgets = True
        ms_val = int(val)
        self.unit_var.set("ms")
        self.entry_interval.delete(0, tk.END)
        self.entry_interval.insert(0, str(ms_val))
        cps = 1000.0 / ms_val if ms_val > 0 else 0
        self.cps_display_lbl.config(text=f"({cps:.1f} Clicks/sec)")
        self._updating_widgets = False

    def _on_entry_interval_changed(self, event=None):
        if self._updating_widgets:
            return
        try:
            val = float(self.entry_interval.get())
            unit = self.unit_var.get()
            if unit == "ms":
                ms_val = int(val)
                self._updating_widgets = True
                self.speed_slider.set(min(1000, max(1, ms_val)))
                self._updating_widgets = False
                cps = 1000.0 / val if val > 0 else 0
                self.cps_display_lbl.config(text=f"({cps:.1f} Clicks/sec)")
            elif unit == "sec":
                cps = 1.0 / val if val > 0 else 0
                self.cps_display_lbl.config(text=f"({cps:.1f} Clicks/sec)")
            elif unit.startswith("Hz"):
                self.cps_display_lbl.config(text=f"({val:.1f} Clicks/sec)")
        except ValueError:
            pass

    def _on_unit_changed(self, event=None):
        self._on_entry_interval_changed()

    def _on_pick_coordinate(self):
        self.root.iconify()
        time.sleep(0.3)
        coord = HyprlandCursor.pick_coordinate()
        self.root.deiconify()
        if coord:
            self.loc_mode_var.set("fixed")
            self.entry_x.delete(0, tk.END)
            self.entry_x.insert(0, str(coord[0]))
            self.entry_y.delete(0, tk.END)
            self.entry_y.insert(0, str(coord[1]))

    def _on_lock_current_workspace(self):
        curr_id = HyprlandCursor.get_active_workspace()
        if curr_id is not None:
            self.ws_lock_var.set(f"Workspace {curr_id}")

    # --- Engine Controls & IPC ---

    def _apply_gui_settings_to_engine(self):
        # Workspace Guard
        ws_val = self.ws_lock_var.get()
        if "Workspace " in ws_val:
            try:
                self.engine.target_workspace = int(ws_val.replace("Workspace ", "").strip())
            except ValueError:
                self.engine.target_workspace = "any"
        else:
            self.engine.target_workspace = "any"
        # Interval
        try:
            val = float(self.entry_interval.get())
            unit = self.unit_var.get()
            if unit == "ms":
                self.engine.interval_sec = max(0.001, val / 1000.0)
            elif unit == "sec":
                self.engine.interval_sec = max(0.001, val)
            elif unit.startswith("Hz"):
                self.engine.interval_sec = max(0.001, 1.0 / val) if val > 0 else 0.1
        except ValueError:
            self.engine.interval_sec = 0.1

        # Location
        self.engine.location_mode = self.loc_mode_var.get()
        try:
            self.engine.fixed_x = int(self.entry_x.get())
            self.engine.fixed_y = int(self.entry_y.get())
        except ValueError:
            self.engine.fixed_x, self.engine.fixed_y = 0, 0

        # Button & Action
        self.engine.button = self.btn_var.get()
        self.engine.click_type = self.action_var.get()

        # Repeat Count
        if self.repeat_mode_var.get() == "count":
            try:
                self.engine.target_clicks = int(self.entry_count.get())
            except ValueError:
                self.engine.target_clicks = 100
        else:
            self.engine.target_clicks = 0

        # Delay
        try:
            self.engine.start_delay = float(self.entry_delay.get())
        except ValueError:
            self.engine.start_delay = 0.0

    def _on_start_click(self):
        self._apply_gui_settings_to_engine()
        success = self.engine.start()
        if success:
            notify_desktop("AutoClicker Started", f"Interval: {self.engine.interval_sec*1000:.0f}ms | Button: {self.engine.button}")
        else:
            if not UInputMouseManager.is_uinput_writable():
                self.uinput_ok = False
                self._update_permission_ui()
                messagebox.showwarning(
                    "Permissions Needed",
                    "Cannot start: /dev/uinput is not writable.\n"
                    "Click '⚡ Fix Permanently' or run:\n"
                    f"sudo {SETUP_SCRIPT}"
                )

    def _on_stop_click(self):
        self.engine.stop()
        notify_desktop("AutoClicker Stopped")

    def _handle_ipc_cmd(self, action, payload):
        """Called on background IPC thread when global hotkey or CLI triggers."""
        if action == "toggle":
            now = time.time()
            if hasattr(self, "_last_toggle_time") and (now - self._last_toggle_time < 0.35):
                return {"status": "debounced", "running": self.engine.running}
            self._last_toggle_time = now

            def _toggle_on_main():
                if self.engine.running:
                    self._on_stop_click()
                else:
                    self._on_start_click()
            self.root.after(0, _toggle_on_main)
            return {"status": "ok", "running": not self.engine.running}

        elif action == "start":
            self.root.after(0, self._on_start_click)
            return {"status": "ok", "running": True}

        elif action == "stop":
            self.root.after(0, self._on_stop_click)
            return {"status": "ok", "running": False}

        return None  # Let default IPCServer handle config/status

    def _on_engine_status_change(self, running, message):
        def _update_ui():
            if running:
                self.status_badge.config(text=" CLICKING... ", bg=self.c_green, fg=self.c_crust)
            else:
                text_msg = " READY " if message == "Stopped" else f" {message.upper()} "
                bg_color = self.c_surface if message == "Stopped" else self.c_red
                fg_color = self.c_text if message == "Stopped" else self.c_crust
                self.status_badge.config(text=text_msg, bg=bg_color, fg=fg_color)
        self.root.after(0, _update_ui)

    # --- Profile Storage ---

    def _load_profiles_data(self):
        if not os.path.exists(PROFILES_DIR):
            os.makedirs(PROFILES_DIR, exist_ok=True)
        if not os.path.exists(PROFILES_FILE):
            default_profiles = {
                "Gaming Hyper (20ms)": {"interval": "20", "unit": "ms", "button": "left", "action": "single", "loc": "current"},
                "Fast Clicker (50ms)": {"interval": "50", "unit": "ms", "button": "left", "action": "single", "loc": "current"},
                "AFK Farmer (1s)": {"interval": "1", "unit": "sec", "button": "left", "action": "single", "loc": "current"}
            }
            with open(PROFILES_FILE, "w") as f:
                json.dump(default_profiles, f, indent=2)

        try:
            with open(PROFILES_FILE, "r") as f:
                data = json.load(f)
                self.preset_cb["values"] = list(data.keys())
                if data:
                    self.preset_cb.current(0)
        except Exception:
            pass

    def _on_save_preset(self):
        name = tk.simpledialog.askstring("Save Profile", "Enter preset profile name:", parent=self.root)
        if not name:
            return
        profiles = {}
        if os.path.exists(PROFILES_FILE):
            try:
                with open(PROFILES_FILE, "r") as f:
                    profiles = json.load(f)
            except Exception:
                pass
        profiles[name] = {
            "interval": self.entry_interval.get(),
            "unit": self.unit_var.get(),
            "button": self.btn_var.get(),
            "action": self.action_var.get(),
            "loc": self.loc_mode_var.get(),
            "x": self.entry_x.get(),
            "y": self.entry_y.get(),
            "workspace": self.ws_lock_var.get(),
            "repeat": self.repeat_mode_var.get(),
            "count": self.entry_count.get(),
            "delay": self.entry_delay.get()
        }
        with open(PROFILES_FILE, "w") as f:
            json.dump(profiles, f, indent=2)
        self.preset_cb["values"] = list(profiles.keys())
        self.preset_cb.set(name)
        messagebox.showinfo("Profile Saved", f"Profile '{name}' saved successfully!")

    def _on_load_preset(self):
        name = self.preset_cb.get()
        if not name or not os.path.exists(PROFILES_FILE):
            return
        try:
            with open(PROFILES_FILE, "r") as f:
                profiles = json.load(f)
                if name in profiles:
                    p = profiles[name]
                    self.entry_interval.delete(0, tk.END)
                    self.entry_interval.insert(0, p.get("interval", "100"))
                    self.unit_var.set(p.get("unit", "ms"))
                    self.btn_var.set(p.get("button", "left"))
                    self.action_var.set(p.get("action", "single"))
                    self.loc_mode_var.set(p.get("loc", "current"))
                    if "x" in p: self.entry_x.delete(0, tk.END); self.entry_x.insert(0, p["x"])
                    if "y" in p: self.entry_y.delete(0, tk.END); self.entry_y.insert(0, p["y"])
                    if "workspace" in p: self.ws_lock_var.set(p["workspace"])
                    if "repeat" in p: self.repeat_mode_var.set(p["repeat"])
                    if "count" in p: self.entry_count.delete(0, tk.END); self.entry_count.insert(0, p["count"])
                    if "delay" in p: self.entry_delay.delete(0, tk.END); self.entry_delay.insert(0, p["delay"])
                    self._on_entry_interval_changed()
        except Exception as e:
            messagebox.showerror("Error", f"Could not load profile: {e}")


def launch_gui():
    root = tk.Tk(className="hypr-autoclicker")
    app = ResponsiveAutoClickerGUI(root)
    root.mainloop()


if __name__ == "__main__":
    launch_gui()
