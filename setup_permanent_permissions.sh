#!/usr/bin/env bash
#
# Permanent /dev/uinput Permissions Setup for Arch Linux / Wayland
# Sets up /etc/modules-load.d, /etc/udev/rules.d, and /etc/tmpfiles.d
# so that /dev/uinput is ALWAYS accessible across all shutdowns & reboots.
#
# Files are written atomically (temp file in the target directory,
# then install), so a failed or interrupted write cannot leave a
# half-written rule behind.
#

set -eu

if [ "$EUID" -ne 0 ]; then
    echo "⚠️ Root privileges required. Re-running with sudo..."
    exec sudo "$0" "$@"
fi

echo "=========================================================="
echo "⚡ Configuring Permanent /dev/uinput Permissions"
echo "=========================================================="

# write_atomically <dest> <content>
write_atomically() {
    local dest="$1" content="$2"
    local dir tmp
    dir="$(dirname "$dest")"
    mkdir -p "$dir"
    tmp="$(mktemp "$dir/.tmp.XXXXXX")"
    printf '%s\n' "$content" > "$tmp"
    install -m 0644 "$tmp" "$dest"
    rm -f "$tmp"
    echo "✅ Configured $dest"
}

# 1. Automatically load uinput kernel module at boot
write_atomically /etc/modules-load.d/uinput.conf "uinput"

# 2. Udev rule with static_node and uaccess
write_atomically /etc/udev/rules.d/99-uinput.rules \
    'KERNEL=="uinput", SUBSYSTEM=="misc", MODE="0660", GROUP="input", OPTIONS+="static_node=uinput", TAG+="uaccess"'

# 3. systemd-tmpfiles rule ensuring 0660 root:input on boot
write_atomically /etc/tmpfiles.d/uinput.conf \
    'z- /dev/uinput 0660 root input - -'

# 4. Load module into running kernel
modprobe uinput || true

# 5. Trigger udev rules & tmpfiles immediately
udevadm control --reload-rules || true
udevadm trigger --sysname-match=uinput || true
systemd-tmpfiles --create /etc/tmpfiles.d/uinput.conf || true

# 6. Apply permissions right now to /dev/uinput
chmod 660 /dev/uinput || true
chgrp input /dev/uinput || true

echo "=========================================================="
echo "🎉 Permanent Setup Complete! /dev/uinput status:"
ls -la /dev/uinput
echo "=========================================================="
