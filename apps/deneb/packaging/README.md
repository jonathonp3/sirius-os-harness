# Harness desktop host service packaging

This is the standalone host service for the shared `harness-desktop` backend.
The binary, helper, desktop entry, and service unit all use the
`harness-desktop` name. The service uses its `harness-desktop` data paths under
`~/.config/harness-desktop` and `~/.local/share/harness-desktop`.

Install:

```text
/usr/bin/harness-desktop
/usr/share/harness-desktop/ui/index.html
/usr/share/harness-desktop/ui/assets/
/usr/share/harness-desktop/models.json
/usr/lib/systemd/user/harness-desktop.service
```

Run as a user service:

```bash
systemctl --user daemon-reload
systemctl --user enable --now harness-desktop.service
```
