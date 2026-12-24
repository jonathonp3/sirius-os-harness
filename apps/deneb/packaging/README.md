# Harness desktop host service packaging

This is the standalone host service for the shared `harness-desktop` backend.
The binary, helper, desktop entry, and service unit all use the
`harness-desktop` name. The service uses its `harness-desktop` data paths under
`~/.config/harness-desktop` and `~/.local/share/harness-desktop`.
The installer also creates a `harness` shortcut in the same bin directory for
headless commands such as `harness headless "run the tests"`.

Install:

```text
/usr/bin/harness-desktop
/usr/bin/harness -> /usr/bin/harness-desktop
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
