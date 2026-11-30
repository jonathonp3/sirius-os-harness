# Local Harness Flatpak

App ID: `org.jonathonp3.LocalHarness`

This local package uses the release `harness` binary and the committed
`apps/local-harness/ui` assets. It uses the same GNOME 51 runtime as the
existing Local Harness packaging.

The GitHub workflow builds both this app and Altair and uploads the signed
`.flatpak` bundle plus repository metadata as artifacts.
