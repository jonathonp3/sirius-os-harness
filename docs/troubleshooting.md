# Troubleshooting

## Flatpak remote or signature errors

Re-add the remote with the current public key:

```bash
wget2 -q -O /tmp/sirius-os-harness.gpg https://raw.githubusercontent.com/jonathonp3/sirius-os-harness/main/sirius-os-harness.gpg

sudo flatpak remote-delete --system altair-native 2>/dev/null || true
sudo flatpak remote-delete --system local-harness-gtk 2>/dev/null || true

sudo flatpak remote-add --system --if-not-exists \
  --gpg-import=/tmp/sirius-os-harness.gpg \
  local-harness-gtk https://jonathonp3.github.io/sirius-os-harness/local-harness-gtk/local-harness-gtk.flatpakrepo
```

Use the same pattern for `altair-native` and its repository URL.

## Local Harness GTK cannot reach a model

```bash
systemctl --user status llama-server
curl -sS http://127.0.0.1:8080/health
```

Start or restart the service:

```bash
systemctl --user restart llama-server
journalctl --user -u llama-server -n 100 --no-pager
```

## Model switch fails or rolls back

Check the selected file:

```bash
cat ~/.config/local-harness/selected-model.json
```

Check the helper and the service:

```bash
~/.local/bin/local-harness-modelctl list
~/.local/bin/local-harness-modelctl select /path/to/model.gguf
journalctl --user -u llama-server -n 100 --no-pager
```

The GTK app waits in the background; it does not need to restart. The old model
is restored if health checks fail.

## Hugging Face download issues

- Confirm the file ends in `.gguf`.
- Check free space in `~/.local/share/llama.cpp/models`.
- Cancel and retry if the progress bar stops.
- Gated repositories need `HF_TOKEN` or `~/.cache/huggingface/token`.
- Close and reopen Models after installation to see the new GGUF card.

## Spelling does not work

Install a Hunspell dictionary such as `hunspell-en` on the host, then restart
Local Harness GTK. The app uses libspelling and falls back through `en_US`,
`en_GB`, and `en`.

## MCP tools fail

Open **MCP → Reload**. Confirm the configured server command exists on the host
and is executable. The MCP panel lists the server, transport, tools, and failure
text.

## Text looks too small

Open **Settings → Appearance → Text size**. The minimum is 10 pt; 12 pt is the
default. Settings values and diagnostics have Copy buttons.

## AppImage update

The AppImages use GitHub Releases:

```text
Altair:            latest-desktop
Local Harness:     latest-gtk
```

Gearlever update source:

```text
Repository:  jonathonp3/sirius-os-harness
File:        LocalHarnessGtk-*.AppImage
```

Both releases publish:

```text
*.AppImage
*.AppImage.zsync
```

If an update does not appear, confirm the installed AppImage is the one from the
current `latest-gtk` or `latest-desktop` release, not an older local copy.

## GNOME Software

GNOME Software reads the AppStream metadata installed by the Flatpak. Refresh
the Flatpak metadata:

```bash
flatpak update --appstream
```

If the app is missing, confirm the remote is present:

```bash
flatpak remotes --system
flatpak remote-ls --system local-harness-gtk
```

## Logs

```bash
flatpak run org.jonathonp3.LocalHarness.Gtk
flatpak run org.siriusos.Altair.Native
```

For the local model service:

```bash
journalctl --user -u llama-server -n 100 --no-pager
```

## Related

- [Installation](install.md)
- [Features](features.md)
- [Models and providers](models.md)
