# Agent instructions

Read [docs/build-and-release.md](docs/build-and-release.md) before touching
anything that ships in an AppImage.

## Hard rules

These are not preferences. Breaking them has already caused real breakage.

1. **Do not build AppImages locally.** `npm run dist`, `electron-builder`, and
   `package-appimage.sh` are for CI only. Local `cargo build` and `cargo test`
   are fine for checking that a change compiles.

2. **Do not copy anything into `~/.local/appimages/`.** Not a local build, not
   a downloaded release, not a "quick fix". Gearlever tracks that path along
   with a recorded version, embedded zsync information, and a generated desktop
   entry. Replacing the file behind its back desynchronises all four. There is
   no repair short of removing and re-adding the app.

3. **Do not use `gearlever --update --force` on a running app.** It fails with
   `Text file busy`. Closing the app to work around it can destroy an unsaved
   session. Ask the user to quit it.

4. **Do not hand-edit the `latest` release** unless explicitly asked. The
   workflows publish and prune it.

5. **Do not bump a version without pushing it.** A bump that never reaches
   `main` leaves `package.json` or `Cargo.toml` disagreeing with the shipped
   artifact.

6. **Verify from the published artifact, not the build log.** Download the
   AppImage from `latest`, extract it, and confirm the change is inside.

## The only supported release path

```text
edit source -> bump version -> push to main -> CI builds -> publish to `latest`
-> user updates with Gearlever
```

Every AppImage publishes to one consolidated release,
`releases/tag/latest`. Gearlever reads GitHub's `/releases/latest` endpoint,
which returns only the newest non-prerelease release. Publishing to an
app-specific tag such as `latest-<product>` makes the build invisible to
Gearlever.

## Changing tunables

Budgets, sampling and timeouts live in `crates/harness-engine` and reach every
app from there. The procedure — where each value lives, how to change it, how to
verify it, and which `HARNESS_*` variables override it without a rebuild — is in
[docs/tunables.md](docs/tunables.md). Do not hardcode a shared value in an app's
config; add it to `SessionTunables` instead.

## Version sources

| App | Bump this | Workflow |
| --- | --- | --- |
| Deneb | `apps/deneb/desktop/package.json` | `deneb.yml` |
| Lyra | `apps/lyra/desktop/package.json` | `lyra.yml` |
| Vega | `apps/vega/Cargo.toml` | `vega.yml` |
| Altair | `apps/altair/Cargo.toml` | `altair.yml` |

Bumping a `Cargo.toml` version requires `cargo generate-lockfile`, because the
workspace lockfile records the crate's own version. CI builds with `--locked`
and fails otherwise.

Also update the matching `<release version="...">` entry in the app's
metainfo file. Nothing does this automatically, and it has already drifted.

## Naming

The app directories are the four product names: `apps/altair`, `apps/deneb`,
`apps/lyra`, and `apps/vega`.

| Product | Directory | Cargo package | Executables | npm package |
| --- | --- | --- | --- | --- |
| Altair | `apps/altair/` | `altair` | `altair` | n/a |
| Deneb | `apps/deneb/` | `harness-desktop` | `harness-desktop` backend, `deneb` Electron | `@sirius/deneb`, `@sirius/deneb-ui` |
| Lyra | `apps/lyra/` | n/a | `lyra` Electron | `@sirius/lyra`, `@sirius/lyra-ui` |
| Vega | `apps/vega/` | `vega` | `vega` | n/a |

The desktop backend in `apps/deneb/` is shared by Deneb and Lyra. Its binary is
`harness-desktop`; both Electron packages and the standalone host service use
that path.

The app IDs and AppImage prefixes match the product names:

| Product | App ID | AppImage prefix |
| --- | --- | --- |
| Altair | `org.siriusos.Altair` | `Altair-` |
| Deneb | `org.siriusos.Deneb` | `Deneb-` |
| Lyra | `org.siriusos.Lyra` | `Lyra-` |
| Vega | `org.siriusos.Vega` | `Vega-` |

Changing an app ID or asset prefix is a breaking update: existing Gearlever
entries must be removed and the app installed fresh.

## If a build fails

Read the log, fix the cause, push again. Do not route around CI.

```bash
gh run list --branch main --limit 6
gh run view <run-id> --log-failed
```

A run finishing in well under a minute usually failed before compiling.
