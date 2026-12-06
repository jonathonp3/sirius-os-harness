#!/bin/bash
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

sudo install -Dm644 "$HERE/iwlwifi-resume.conf" /etc/modprobe.d/iwlwifi-resume.conf
sudo install -Dm755 "$HERE/iwlwifi-sleep.sh" /etc/iwlwifi-sleep.sh
sudo install -Dm644 "$HERE/iwlwifi-reload.service" /etc/systemd/system/iwlwifi-reload.service

sudo systemctl daemon-reload
sudo systemctl enable iwlwifi-reload.service

sudo nmcli connection modify Lightblue 802-11-wireless.powersave 2
sudo iw dev wlp1s0f0 set power_save off 2>/dev/null || true

echo "Installed iwlwifi resume workaround."
echo "Reboot once, then suspend/resume and check /var/log/iwlwifi-resume.log."
