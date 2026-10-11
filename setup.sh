#!/usr/bin/env bash
#
# Master Setup & Installer for Hyprland Auto Clicker
#

set -e

APP_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BIN_PATH="$APP_DIR/hypr-autoclicker"
TARGET_BIN_DIR="$HOME/.local/bin"
TARGET_BIN="$TARGET_BIN_DIR/hypr-autoclicker"
USER_KEYBINDS="$HOME/.config/hypr/UserConfigs/UserKeybinds.conf"
WINDOW_RULES="$HOME/.config/hypr/UserConfigs/WindowRules.conf"
DESKTOP_DIR="$HOME/.local/share/applications"
ICON_DIR="$HOME/.local/share/icons/hicolor/scalable/apps"

echo "=========================================================="
echo "⚡ Installing Hyprland Mouse Auto Clicker"
echo "=========================================================="

# 1. Make scripts executable
chmod +x "$APP_DIR/hypr-autoclicker" "$APP_DIR/autoclicker_core.py" "$APP_DIR/autoclicker_cli.py" "$APP_DIR/autoclicker_gui.py" "$APP_DIR/setup.sh" "$APP_DIR/setup_permanent_permissions.sh"

# 2. Virtual Environment Setup
if [ ! -d "$APP_DIR/.venv" ]; then
    echo "Creating Python virtual environment..."
    python3 -m venv "$APP_DIR/.venv"
fi

echo "Installing evdev dependency..."
"$APP_DIR/.venv/bin/pip" install evdev --quiet

# 3. Create wrapper in ~/.local/bin
mkdir -p "$TARGET_BIN_DIR"

cat << EOF > "$TARGET_BIN"
#!/usr/bin/env bash
exec "$APP_DIR/.venv/bin/python3" "$APP_DIR/hypr-autoclicker" "\$@"
EOF

chmod +x "$TARGET_BIN"
echo "✅ Installed executable launcher to: $TARGET_BIN"

# 4. Install Desktop Launcher & App Icon
mkdir -p "$DESKTOP_DIR" "$ICON_DIR"
if [ -f "$APP_DIR/assets/hypr-autoclicker.svg" ]; then
    cp "$APP_DIR/assets/hypr-autoclicker.svg" "$ICON_DIR/hypr-autoclicker.svg"
fi

cat << EOF > "$DESKTOP_DIR/hypr-autoclicker.desktop"
[Desktop Entry]
Version=1.0
Type=Application
Name=Hyprland Auto Clicker
GenericName=Mouse Auto Clicker
Comment=Fast mouse auto clicker for Wayland / Hyprland
Exec=$TARGET_BIN
Icon=hypr-autoclicker
Terminal=false
Categories=Utility;Accessibility;
Keywords=autoclicker;mouse;click;clicker;hyprland;wayland;
StartupWMClass=hypr-autoclicker
EOF

update-desktop-database "$DESKTOP_DIR" 2>/dev/null || true
gtk-update-icon-cache "$HOME/.local/share/icons/hicolor" 2>/dev/null || true
echo "✅ Installed desktop entry: App Launcher (Win + D) now includes 'Hyprland Auto Clicker'!"

# 5. Hyprland Window Rules
if [ -f "$WINDOW_RULES" ]; then
    sed -i '/hypr-autoclicker/d' "$WINDOW_RULES"
    echo "" >> "$WINDOW_RULES"
    echo "# Hyprland Auto Clicker rules" >> "$WINDOW_RULES"
    echo "windowrule = match:class ^(hypr-autoclicker)$, float on, size 540 760, center on" >> "$WINDOW_RULES"
    echo "✅ Added Hyprland window rules to: $WINDOW_RULES"
fi

# 6. JaKooLit Dotfiles REDACTED-VERSION Keybinding Setup (SUPER + ALT + 1)
if [ -f "$USER_KEYBINDS" ]; then
    # Clean previous older keybind entries if needed
    sed -i '/hypr-autoclicker/d' "$USER_KEYBINDS"
    echo "" >> "$USER_KEYBINDS"
    echo "# AutoClicker Toggle Shortcut (SUPER + ALT + 1)" >> "$USER_KEYBINDS"
    echo "bindd = \$mainMod ALT, 1, Toggle AutoClicker, exec, $TARGET_BIN --toggle" >> "$USER_KEYBINDS"
    echo "✅ Registered 'SUPER + ALT + 1' shortcut in: $USER_KEYBINDS"
    hyprctl reload >/dev/null 2>&1 || true
fi

# 7. Check /dev/uinput permissions
echo "----------------------------------------------------------"
if [ -w "/dev/uinput" ]; then
    echo "✅ /dev/uinput is currently writable!"
else
    echo "⚠️ /dev/uinput is NOT writable."
    echo "Run the one-time permanent permissions setup:"
    echo "  sudo $APP_DIR/setup_permanent_permissions.sh"
fi

echo "=========================================================="
echo "🎉 Setup Complete!"
echo "• Open from App Launcher : Win + D -> Search 'Auto Clicker'"
echo "• Open from Terminal     : hypr-autoclicker"
echo "• Global Hotkey          : SUPER + ALT + 1"
echo "=========================================================="
