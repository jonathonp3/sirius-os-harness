# Releases

Latest builds for the Sirius OS Harness apps.

All AppImages are published to one consolidated release:

```text
https://github.com/jonathonp3/sirius-os-harness/releases/tag/latest
```

| App | Assets |
| --- | --- |
| **Altair** | `Altair-*.AppImage`, `.zsync` |
| **Deneb** | `Deneb-*.AppImage`, `.zsync` |
| **Vega** | `Vega-*.AppImage`, `.zsync` |
| **Lyra** | `Lyra-*.AppImage`, `.zsync` |

App IDs and asset prefixes now match the product names. Existing installations
created under the previous IDs or prefixes need to be removed and installed
fresh.

The legacy `latest-<product>` tags are no longer published to. Gearlever reads
GitHub's `/releases/latest` endpoint, which resolves to the consolidated
release, so a build published only to an app-specific tag is invisible to it.

## Update sources

Gearlever and AppImageUpdate use the embedded update information, which points at the matching release channel above.

- [Installation guide](docs/install.md)
- [Troubleshooting](docs/troubleshooting.md)
