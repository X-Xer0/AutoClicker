#!/usr/bin/env bash
#
# Permanent /dev/uinput Permissions Setup for Arch Linux / Wayland
# Sets up /etc/modules-load.d, /etc/udev/rules.d, and /etc/tmpfiles.d
# so that /dev/uinput is ALWAYS accessible across all shutdowns & reboots.
#

set -e

if [ "$EUID" -ne 0 ]; then
    echo "⚠️ Root privileges required. Re-running with sudo..."
    exec sudo "$0" "$@"
fi

echo "=========================================================="
echo "⚡ Configuring Permanent /dev/uinput Permissions"
echo "=========================================================="

# 1. Automatically load uinput kernel module at boot
mkdir -p /etc/modules-load.d
echo "uinput" > /etc/modules-load.d/uinput.conf
echo "✅ Added 'uinput' to /etc/modules-load.d/uinput.conf"

# 2. Udev rule with static_node and uaccess
mkdir -p /etc/udev/rules.d
cat << 'EOF' > /etc/udev/rules.d/99-uinput.rules
KERNEL=="uinput", SUBSYSTEM=="misc", MODE="0660", GROUP="input", OPTIONS+="static_node=uinput", TAG+="uaccess"
EOF
echo "✅ Configured /etc/udev/rules.d/99-uinput.rules"

# 3. systemd-tmpfiles rule ensuring 0660 root:input on boot
mkdir -p /etc/tmpfiles.d
cat << 'EOF' > /etc/tmpfiles.d/uinput.conf
z- /dev/uinput 0660 root input - -
EOF
echo "✅ Configured /etc/tmpfiles.d/uinput.conf"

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
