# Gearlever releases and updates

Gearlever is the supported way to install and update the AppImages. Do not
replace files under `~/.local/appimages/` by hand. Gearlever tracks the AppImage
path, versioned filename, zsync update information, and desktop entry together;
manual replacement makes those records disagree.

## How Gearlever finds an update

Gearlever does not use the release tag embedded in the AppImage. Its GitHub
updater requests:

```text
https://api.github.com/repos/jonathonp3/sirius-os-harness/releases/latest
```

It then matches the provider filename pattern, for example:

```text
Deneb-*.AppImage.zsync
```

GitHub's `/releases/latest` endpoint returns exactly one release: the newest
published, non-prerelease release. If the newest release contains only Lyra or
only one app, Gearlever reports:

```text
found 0 possible file targets
```

That is why releases must be published to the consolidated `latest` release,
not just to an app-specific tag.

## Release contract

The consolidated release is:

```text
https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest
```

It must contain the current AppImage and `.zsync` for every AppImage product,
plus any Flatpak bundles that are published:

```text
AltairNative-<version>.AppImage
AltairNative-<version>.AppImage.zsync
AltairNative-<version>.flatpak
VegaGtk-<version>.AppImage
VegaGtk-<version>.AppImage.zsync
VegaGtk-<version>.flatpak
Deneb-<version>.AppImage
Deneb-<version>.AppImage.zsync
Lyra-<version>.AppImage
Lyra-<version>.AppImage.zsync
Lyra-<version>.flatpak
```

The legacy `latest-<product>` tags are no longer published to. Every workflow
publishes straight to the consolidated `latest` release, and each workflow
prunes that product's previous assets after a successful upload, so the release
cannot drift back to a stale build.

## Publishing a new build

Publishing is automated. Pushing to `main` runs the product workflow, which
builds from the committed source, publishes to `latest`, and prunes the
previous version's assets. Do not build or upload locally.

The workflows are:

```text
.github/workflows/desktop.yml        Deneb Electron
.github/workflows/lyra-appimage.yml  Lyra Electron
.github/workflows/gtk-appimage.yml   Vega GTK
.github/workflows/altair-gtk.yml     Altair Native
```

Manual steps, only if a workflow is broken:

1. Bump the version in the app metadata. Never rebuild a release and reuse the
   old version; Gearlever uses the version and zsync hash to decide whether an
   update exists.
2. Build from the committed GitHub source, not from an uncommitted local tree.
3. For Deneb, clean-build the UI before packaging:

   ```bash
   cd apps/altair/ui
   rm -rf dist
   node node_modules/vite/bin/vite.js build
   ```

   Confirm that the JavaScript and CSS names in `dist/index.html` exist in
   `dist/assets/`. A stale `index.html` causes a black window because both
   assets return 404.
4. Verify the packaged resources, not just the build directory:

   ```bash
   grep -o 'assets/[^" ]*' \
     apps/altair/desktop/release/linux-unpacked/resources/ui/index.html
   ls apps/altair/desktop/release/linux-unpacked/resources/ui/assets
   ```

5. Publish the `.AppImage` **and** `.AppImage.zsync` to the consolidated
   `latest` release. Replace the previous version's assets; do not leave old
   versions visible unless they are deliberately kept.
6. Use Gearlever to update:

   ```text
   Gearlever → <app> → Update
   ```

7. After updating, verify the installed version from the desktop entry or the
   AppImage filename. Do not fix a failed update by copying a file into
   `~/.local/appimages/`.

## Local-build rule

Local artifacts are for testing only. They are not the release source of truth.
If a local build fixes a problem, commit the source, rebuild through the release
process, publish to GitHub, and let Gearlever install that published artifact.
This keeps the installed AppImage, its versioned Gearlever copy, and its update
metadata consistent.

Never copy a local build into `~/.local/appimages/`. That path is tracked by
Gearlever, and replacing the file behind its back desynchronises the recorded
version, the embedded zsync information, and the desktop entry. There is no
repair short of removing and re-adding the app.

The full procedure, including version bumping and AppStream metadata, is in
[Build and release process](build-and-release.md).

## Troubleshooting Gearlever

Check which release GitHub considers latest:

```bash
gh api repos/jonathonp3/sirius-os-harness/releases/latest \
  --jq '.tag_name, (.assets[] | .name)'
```

It must print `latest` and include the app's AppImage and `.zsync` names.

Check the Gearlever log:

```bash
tail -100 ~/.var/app/it.mijorus.gearlever/.local/state/gearlever/gearlever.log
```

`found 0 possible file targets` means the latest release does not contain a
filename matching the app's update pattern.

## Related

- [Automatic updates](updates.md)
- [Provider manager](provider-manager.md)
- [Troubleshooting](troubleshooting.md)
