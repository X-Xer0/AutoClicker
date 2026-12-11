#!/usr/bin/env bash
#
# Master Setup & Installer for Hyprland Auto Clicker (Rust)
#
# Builds the release binary with Cargo, installs it to ~/.local/bin,
# and registers the desktop entry, Hyprland window rule, and the
# SUPER + ALT + 1 toggle keybind. Both the legacy Hyprland .conf
# files and the current Lua configs are supported.
#
# Hyprland config edits are confined to marked managed blocks and a
# timestamped backup of each edited file is kept next to it.
#

set -eu

APP_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BIN_SRC="$APP_DIR/target/release/hypr-autoclicker"
TARGET_BIN_DIR="$HOME/.local/bin"
TARGET_BIN="$TARGET_BIN_DIR/hypr-autoclicker"
DESKTOP_DIR="$HOME/.local/share/applications"
ICON_DIR="$HOME/.local/share/icons/hicolor/scalable/apps"

LEGACY_KEYBINDS="$HOME/.config/hypr/UserConfigs/UserKeybinds.conf"
LEGACY_WINDOW_RULES="$HOME/.config/hypr/UserConfigs/WindowRules.conf"
LUA_KEYBINDS="$HOME/.config/hypr/UserConfigs/user_keybinds.lua"
LUA_WINDOW_RULES="$HOME/.config/hypr/UserConfigs/user_window_rules.lua"

echo "=========================================================="
echo "⚡ Installing Hyprland Mouse Auto Clicker (Rust)"
echo "=========================================================="

# 1. Build with Cargo
if ! command -v cargo >/dev/null 2>&1; then
    echo "❌ cargo not found. Install Rust first, e.g.: sudo pacman -S rust" >&2
    echo "   or via rustup: https://rustup.rs" >&2
    exit 1
fi
echo "Building release binary (cargo build --release --locked)..."
(cd "$APP_DIR" && cargo build --release --locked)
if [ ! -x "$BIN_SRC" ]; then
    echo "❌ Build did not produce $BIN_SRC" >&2
    exit 1
fi
chmod +x "$APP_DIR/setup.sh" "$APP_DIR/setup_permanent_permissions.sh"

# 2. Install binary to ~/.local/bin (symlink, so rebuilds are picked up)
mkdir -p "$TARGET_BIN_DIR"
ln -sf "$BIN_SRC" "$TARGET_BIN"
echo "✅ Installed executable launcher to: $TARGET_BIN -> $BIN_SRC"

# 3. Desktop launcher & app icon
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

command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$DESKTOP_DIR" 2>/dev/null || true
command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache "$HOME/.local/share/icons/hicolor" 2>/dev/null || true
echo "✅ Installed desktop entry: App Launcher (Win + D) includes 'Hyprland Auto Clicker'!"

# --- Managed-block helpers -------------------------------------------------
# Markers delimit exactly the lines this installer owns. Re-running setup
# replaces only those blocks; every other line in the user's config files
# is untouched. A timestamped backup is written before each modification.

backup_file() {
    local target="$1"
    cp "$target" "$target.bak-autoclicker-$(date +%Y%m%d%H%M%S)"
}

# remove_managed_block <file> <begin-marker-regex> <end-marker-regex>
remove_managed_block() {
    local target="$1" begin_re="$2" end_re="$3"
    local tmp
    tmp="$(mktemp)"
    awk -v b="$begin_re" -v e="$end_re" '
        $0 ~ b { skip = 1; next }
        $0 ~ e { skip = 0; next }
        !skip { print }
    ' "$target" > "$tmp"
    cat "$tmp" > "$target"
    rm -f "$tmp"
}

CONFIG_CHANGED=0

# 4a. Legacy Hyprland .conf configs (older setups)
if [ -f "$LEGACY_WINDOW_RULES" ]; then
    backup_file "$LEGACY_WINDOW_RULES"
    remove_managed_block "$LEGACY_WINDOW_RULES" \
        '^# >>> hypr-autoclicker' '^# <<< hypr-autoclicker <<<'
    {
        echo "# >>> hypr-autoclicker (managed by setup.sh) >>>"
        echo "windowrule = match:class ^(hypr-autoclicker)$, float on, size 540 760, center on"
        echo "# <<< hypr-autoclicker <<<"
    } >> "$LEGACY_WINDOW_RULES"
    echo "✅ Hyprland window rule (legacy .conf): $LEGACY_WINDOW_RULES"
    CONFIG_CHANGED=1
fi

if [ -f "$LEGACY_KEYBINDS" ]; then
    backup_file "$LEGACY_KEYBINDS"
    remove_managed_block "$LEGACY_KEYBINDS" \
        '^# >>> hypr-autoclicker' '^# <<< hypr-autoclicker <<<'
    {
        echo "# >>> hypr-autoclicker (managed by setup.sh) >>>"
        printf 'bindd = $mainMod ALT, 1, Toggle AutoClicker, exec, %s --toggle\n' "$TARGET_BIN"
        echo "# <<< hypr-autoclicker <<<"
    } >> "$LEGACY_KEYBINDS"
    echo "✅ Registered 'SUPER + ALT + 1' shortcut (legacy .conf): $LEGACY_KEYBINDS"
    CONFIG_CHANGED=1
fi

# 4b. Current Hyprland Lua configs
if [ -f "$LUA_WINDOW_RULES" ]; then
    if grep -q 'hypr-autoclicker' "$LUA_WINDOW_RULES"; then
        echo "✅ Hyprland window rule already present (lua): $LUA_WINDOW_RULES"
    else
        backup_file "$LUA_WINDOW_RULES"
        {
            echo "-- >>> hypr-autoclicker (managed by setup.sh) >>>"
            echo "apply_window_rule({"
            echo '  name = "hypr-autoclicker-float",'
            echo "  match = {"
            echo '    class = "^(hypr-autoclicker)$",'
            echo "  },"
            echo "  float = true,"
            echo '  size = "540 760",'
            echo "  center = true,"
            echo "})"
            echo "-- <<< hypr-autoclicker <<<"
        } >> "$LUA_WINDOW_RULES"
        echo "✅ Hyprland window rule (lua): $LUA_WINDOW_RULES"
        CONFIG_CHANGED=1
    fi
fi

if [ -f "$LUA_KEYBINDS" ]; then
    backup_file "$LUA_KEYBINDS"
    remove_managed_block "$LUA_KEYBINDS" \
        '^-- >>> hypr-autoclicker' '^-- <<< hypr-autoclicker <<<'
    {
        echo "-- >>> hypr-autoclicker (managed by setup.sh) >>>"
        echo 'unbind("SUPER ALT", "1")'
        printf 'bind("SUPER ALT", "1", exec_cmd("%s --toggle"), { description = "Toggle AutoClicker" })\n' "$TARGET_BIN"
        echo "-- <<< hypr-autoclicker <<<"
    } >> "$LUA_KEYBINDS"
    echo "✅ Registered 'SUPER + ALT + 1' shortcut (lua): $LUA_KEYBINDS"
    CONFIG_CHANGED=1
fi

if [ "$CONFIG_CHANGED" -eq 1 ] && command -v hyprctl >/dev/null 2>&1; then
    hyprctl reload >/dev/null 2>&1 || true
fi

# 5. Check /dev/uinput permissions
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

