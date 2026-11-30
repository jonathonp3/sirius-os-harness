# Altair Flatpak

App ID: `org.siriusos.Altair`

The manifest is a local, architecture-specific package build. It packages the
release binary and the committed UI bundle; it does not compile Rust in the
Flatpak sandbox.

## Build

```bash
cargo build --release -p altair
pnpm --filter @sirius/altair-ui build

flatpak run --filesystem=host org.flatpak.Builder \
  --force-clean \
  --state-dir="$PWD/.flatpak-builder" \
  --repo="$PWD/.flatpak-repo" \
  "$PWD/.flatpak-build" \
  "$PWD/apps/altair/flatpak/org.siriusos.Altair.yml"
```

## Install

```bash
flatpak remote-add --user --if-not-exists --no-gpg-verify \
  altair-local "file://$PWD/.flatpak-repo"

flatpak install --user -y altair-local org.siriusos.Altair
```

## Run

```bash
flatpak run org.siriusos.Altair
```

It serves on `http://127.0.0.1:8792/`.

## Permissions and data

```text
--share=network
--filesystem=home
```

The launcher reads:

```text
/app/share/altair/models.json
/app/share/altair/ui/
~/.config/altair/
~/.config/local-harness/secrets.env
```

Provider keys remain in the host secrets file; they are not bundled into the
Flatpak. The Flatpak uses port `8792` so it can run beside the systemd/user
Altair service on `8791`.

## Notes

This local package is not a Flathub submission. A reproducible Flathub build
should compile the Rust binary inside the SDK and avoid packaging the host-built
`target/release/altair`.

## GitHub Pages

```bash
flatpak remote-add --if-not-exists altair \
  https://jonathonp3.github.io/sirius-os-harness/altair/altair.flatpakrepo
flatpak install altair org.siriusos.Altair
```

The workflow publishes both signed repos and a `latest-build` release.
