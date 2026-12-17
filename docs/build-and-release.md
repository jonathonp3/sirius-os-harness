# Build and release process

This is the authoritative procedure for shipping a Sirius Harness app. Read it
before changing anything that ends up in an AppImage.

The short version: **change the source, bump the version, push to `main`, let
GitHub build it, update with Gearlever.** Never build locally and never copy a
file into `~/.local/appimages/`.

## Why the rules exist

Gearlever tracks four things per AppImage and expects them to agree:

1. the file at `~/.local/appimages/<name>.appimage`
2. the versioned filename it records internally
3. the zsync update information embedded in the AppImage
4. the desktop entry and icon it generated

Copying a hand-built file over the tracked path replaces (1) and leaves (2), (3)
and (4) describing a different build. Gearlever then either offers a bogus
update, offers none at all, or overwrites the file with an older release. There
is no repair path short of removing and re-adding the app.

A local build also has no `.zsync` published and no release entry, so nothing
downstream can verify or update it.

## For agents

Hard rules. These are not preferences.

- **Do not build AppImages locally.** `npm run dist`, `electron-builder`, and
  `package-appimage.sh` are for CI. Local execution is allowed only to check
  that a change compiles, and only with `cargo build` / `cargo test`.
- **Do not copy anything into `~/.local/appimages/`.** Not a build, not a
  release artifact, not a "quick fix". This is the single most damaging thing
  you can do to the update mechanism.
- **Do not force an update on a running AppImage.** It fails with
  `Text file busy`, and closing the app to work around it can destroy an
  unsaved session. Ask the user to quit it.
- **Do not edit the `latest` release by hand** unless the user explicitly asks.
  The workflows publish and prune it.
- **Do not bump a version without pushing it.** A version bump that never
  reaches `main` leaves `package.json` disagreeing with the shipped artifact.
- **Verify from the published artifact, not from the build log.** Extract the
  downloaded AppImage and confirm the change is inside it.
- **Fix Vega and Lyra together.** They are separate front ends — Vega in
  `apps/vega`, Lyra in `apps/lyra` — so a change to one does not
  reach the other. Only what both call through `crates/harness-engine` is
  shared. Anything that lives in an app — sampling and token defaults, prompts,
  config paths, update behaviour, UI state — needs the same change in its
  sibling. A fix described as "for Vega" is not finished until Lyra has it, and
  the reverse. Shared budgets and sampling belong in
  `harness_engine::agent::SessionTunables`; add a shared knob there instead of
  hardcoding it in an app's config literal.

If a build fails, fix the cause and push again. Do not route around CI.

## For the maintainer

### 1. Make the change

Edit source under `apps/` or `crates/`. Run the tests CI runs:

```bash
cargo test --workspace
cargo build --release --locked -p <crate>
```

`--locked` matters. If it fails with `cannot update the lock file`, the
lockfile is stale and CI will fail the same way. Regenerate it and commit it:

```bash
cargo generate-lockfile
```

### 2. Bump the version

Each app reads its version from a different place. Bump the one that applies.

| App | Version source | Workflow |
| --- | --- | --- |
| Deneb | `apps/deneb/desktop/package.json` | `deneb.yml` |
| Lyra | `apps/lyra/desktop/package.json` | `lyra.yml` |
| Vega | `apps/vega/Cargo.toml` | `vega.yml` |
| Altair | `apps/altair/Cargo.toml` | `altair.yml` |

Bumping a `Cargo.toml` version also requires regenerating `Cargo.lock`, because
the workspace lockfile records the crate's own version.

Never reuse a version. Gearlever compares the version in the asset filename
against the installed one, so an identical version reads as "up to date" even
if the bytes changed.

### 3. Push to `main`

```bash
git push origin HEAD:main
```

Each workflow triggers on its own path filter. Check the filters include every
directory you touched, or the build silently will not run:

```text
deneb.yml   apps/deneb/desktop, apps/deneb/ui, apps/deneb/config,
            apps/deneb/src, apps/deneb/Cargo.toml, crates,
            Cargo.toml, Cargo.lock
lyra.yml    apps/lyra/desktop, apps/lyra/ui, apps/lyra/config,
            apps/deneb/src, apps/deneb/Cargo.toml,
            apps/vega/assets/helpers, crates, Cargo.toml, Cargo.lock
vega.yml    apps/vega, crates, Cargo.toml, Cargo.lock
altair.yml  apps/altair, crates, Cargo.toml, Cargo.lock
```

### 4. Watch the build

```bash
gh run list --branch main --limit 6
gh run view <run-id> --log-failed
```

A run that finishes in well under a minute almost always failed before
compiling. Read the log rather than assuming a compile error.

### 5. Confirm the release

```bash
gh api repos/jonathonp3/sirius-os-harness/releases/latest \
  --jq '.tag_name, (.assets[] | .name)'
```

It must print `latest` and list the new version's `.AppImage` and
`.AppImage.zsync`. If the version is unchanged, the bump did not reach the
build or the workflow did not trigger.

### 6. Update with Gearlever

Quit the app first, then in Gearlever pick the app and choose Update.

Gearlever lists every installed AppImage with its version, so confirm the
new version there afterwards. Never force an update against a running app:
closing it to work around `Text file busy` can destroy an unsaved session.

## How the release works

### One consolidated release

Every AppImage publishes to a single release:

```text
https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest
```

Gearlever requests GitHub's `/releases/latest` endpoint, which returns exactly
one release: the newest published, non-prerelease one. Publishing to an
app-specific tag such as `latest-<product>` therefore makes a build
invisible to Gearlever, which reports:

```text
found 0 possible file targets
```

The legacy `latest-<product>` tags are no longer published to. Do not recreate
them.

### Publish, then prune

Each workflow uploads its new assets to `latest`, then deletes that product's
previous assets. Order matters: publishing first means a failed build can never
leave the release without an asset for that product. The prune step matches on
the product's filename prefix only, so it never touches another app's files.

The result is exactly one version per product in `latest`:

```text
Altair-<version>.AppImage + .zsync
Deneb-<version>.AppImage        + .zsync
Lyra-<version>.AppImage         + .zsync
Vega-<version>.AppImage      + .zsync
```

All four app IDs and AppImage prefixes match the product names. Changing one
again is a breaking release: existing Gearlever entries must be removed and
re-added.

When they next publish, the Altair and Vega workflows also delete the retired
`AltairNative-` and `VegaGtk-` assets from `latest`.

### Embedded update information

Each packaging script passes `-u` to `appimagetool`:

```text
gh-releases-zsync|jonathonp3|sirius-os-harness|latest|<Product>-*.AppImage.zsync
```

The fourth field is the release tag. It must stay `latest`. AppImageUpdate and
the in-app "Check for updates" actions read this, so changing the publish target
without changing it here leaves those paths polling a release that no longer
receives builds.

The Electron apps also query the API directly. Both use
`releases/latest` and filter assets by product prefix, so a shared release is
safe.

### The `.zsync` file

`appimagetool` writes `<Product>-<version>.AppImage.zsync` next to the
AppImage. Both must be published. Gearlever uses the zsync to fetch only the
changed blocks, and a missing `.zsync` makes the asset unusable for updates.

## AppStream metadata (appdata)

Each app ships a metainfo file, installed as both `.metainfo.xml` and
`.appdata.xml`:

| App | File |
| --- | --- |
| Deneb | `apps/deneb/packaging/org.siriusos.Deneb.metainfo.xml` |
| Lyra | `apps/lyra/packaging/org.siriusos.Lyra.metainfo.xml` |
| Vega | `apps/vega/packaging/org.siriusos.Vega.metainfo.xml` |
| Altair | `apps/altair/packaging/org.siriusos.Altair.metainfo.xml` |

**Nothing updates these automatically.** The version inside the `<releases>`
block is written by hand and drifts from the app version. This has already
happened: Vega shipped 1.1.46 with metainfo still claiming 1.1.34, and Deneb
shipped 0.3.18 with metainfo claiming 0.2.1.

Treat the metainfo `<release>` entry as part of the version bump. Add a new
entry at the top of `<releases>`:

```xml
<release version="1.1.46" date="2026-12-09">
  <description>
    <p>One line describing what changed.</p>
  </description>
</release>
```

Keep older entries; do not replace them.

What the metadata affects:

- **AppImage desktop integration** copies it into the AppImage so the installed
  entry has a proper name, icon, and changelog.
- It does **not** affect Gearlever's update decision. Gearlever uses the asset
  filename version and the zsync, never the appdata.

So a stale appdata will not break updates, but it will show the wrong version
in software centres and in the AppImage's own metadata. Fix it in the same
commit as the version bump.

## Verifying a release

Do not trust the build log. Download and inspect the artifact:

```bash
cd /tmp && rm -rf verify && mkdir verify && cd verify
gh release download latest --repo jonathonp3/sirius-os-harness \
  --pattern 'Deneb-*.AppImage' --dir .
chmod +x Deneb-*.AppImage
./Deneb-*.AppImage --appimage-extract >/dev/null
grep -o 'your-change' squashfs-root/resources/ui/assets/*.js
```

For the GTK apps, check the binary:

```bash
python3 -c "
d = open('squashfs-root/usr/bin/vega','rb').read()
print('present:', d.count(b'your string'))
"
```

Then confirm the embedded tag is still correct:

```bash
python3 -c "
d = open('Deneb-0.3.18.AppImage','rb').read()
i = d.find(b'gh-releases-zsync')
print(d[i:i+80].decode('ascii','replace'))
"
```

## Troubleshooting

| Symptom | Cause | Fix |
| --- | --- | --- |
| Build fails in ~20s | `Cargo.lock` stale | `cargo generate-lockfile`, commit |
| Build fails on `sourceview5-sys` | Missing `libgtksourceview-5-dev` | Add to the workflow's apt step |
| Workflow did not run | Path filter missed your files | Add the path, push again |
| Gearlever shows no update | New version not on `latest` | Check step 5 |
| `found 0 possible file targets` | Asset published to an app tag | Publish to `latest` |
| `Text file busy` | App is running | Quit it, then update |
| Update installs an old version | Local file copied over the tracked path | Remove and re-add in Gearlever |
| Version unchanged after update | Version not bumped | Bump and push |

## Related

- [Tunables and rebuilds](tunables.md)
- [Gearlever releases and updates](gearlever-releases.md)
- [Automatic updates](updates.md)
- [Installation](install.md)
- [Troubleshooting](troubleshooting.md)
