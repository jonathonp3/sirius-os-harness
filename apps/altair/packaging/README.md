# Altair packaging

Install:

```text
/usr/bin/altair
/usr/share/altair/ui/index.html
/usr/share/altair/ui/assets/
/usr/share/altair/models.json
/usr/lib/systemd/user/altair.service
```

Run as a user service:

```bash
systemctl --user daemon-reload
systemctl --user enable --now altair.service
```
