# Intel BE200 WiFi resume workaround

Workaround for the Yoga Pro 7 `83KF` with Intel Wi-Fi 7 BE200:

```text
Adapter: Intel Wi-Fi 7 BE200 (8086:272b)
Driver:  iwlwifi / iwlmld
Symptom: WiFi does not reconnect after s2idle resume
```

## Symptoms

After resume, NetworkManager reports:

```text
wpa_supplicant couldn't grab this interface
```

and the kernel reports:

```text
iwlwifi: ADVANCED_SYSASSERT
iwlwifi: timeout waiting for FW reset ACK
```

NetworkManager and DHCP are not the cause. The firmware is already dead when
NetworkManager attempts to reconnect.

## Installed workaround

```text
/etc/modprobe.d/iwlwifi-resume.conf
/etc/iwlwifi-sleep.sh
/etc/systemd/system/iwlwifi-reload.service
```

The module option disables 802.11be and power saving:

```text
options iwlwifi disable_11be=1 power_save=0
```

NetworkManager powersave is disabled for the connection:

```text
802-11-wireless.powersave = 2
```

The systemd service runs before `sleep.target` and after it stops:

```text
pre:  nmcli networking off
      modprobe -r iwlmld
      modprobe -r iwlwifi

post: modprobe iwlwifi
      modprobe iwlmld
      nmcli networking on
      systemctl restart NetworkManager
```

The previous `/etc/systemd/system-sleep` hook was intentionally not used.
Fedora's `systemd-sleep` scans `/usr/lib/systemd/system-sleep`; `/etc` is
ignored on this image.

## Install

```bash
cd deploy/iwlwifi-resume
sudo ./install.sh
```

Reboot once to apply `disable_11be=1`, then suspend/resume and verify:

```bash
sudo cat /var/log/iwlwifi-resume.log
nmcli device status
journalctl -b -k | grep -i iwlwifi
```

Expected log:

```text
action=pre
action=post
```

## Verified state

After the first successful resume:

```text
disable_11be=Y
Power save: off
wlp1s0f0: connected
```

No `ADVANCED_SYSASSERT` or `timeout waiting for FW reset ACK` was present.

## Rollback

```bash
sudo systemctl disable --now iwlwifi-reload.service
sudo rm -f /etc/systemd/system/iwlwifi-reload.service
sudo rm -f /etc/iwlwifi-sleep.sh
sudo rm -f /etc/modprobe.d/iwlwifi-resume.conf
sudo systemctl daemon-reload
sudo nmcli connection modify Lightblue 802-11-wireless.powersave 0
```

Then reboot.

## Trade-offs

- WiFi 7 / 802.11be is disabled; the adapter falls back to WiFi 6/6E.
- WiFi power saving is disabled, which can increase battery use.
- The driver is unloaded before sleep and reloaded after resume; network
  reconnection takes a few seconds.

Remove this workaround if a later `linux-firmware`, kernel, or BIOS update fixes
the BE200 resume crash.
