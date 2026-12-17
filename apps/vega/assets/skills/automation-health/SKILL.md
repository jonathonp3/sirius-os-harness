---
name: automation-health
display-name: Automation Health
description: Use for scheduled or manual system-health automation. Run the sirius-harness-health snapshot once, then report HEALTHY, DEGRADED, or FAILED.
---

# Automation Health

Run this command exactly once:

```text
host_bash command="/var/home/jonathon/.local/bin/sirius-harness-health"
```

The snapshot already covers services, Podman, Distrobox, disk, rpm-ostree,
journal errors, and DNF metadata. Do not load journal-check separately and do not
page through the output.

Then report:

```text
HEALTH: HEALTHY | DEGRADED | FAILED

Evidence:
- ...
```

Rules:

- checksum or GPG metadata failure → DEGRADED
- failed/restarting unit, unavailable model, low disk → DEGRADED
- critical service down or filesystem unavailable → FAILED
- never say “normal” or “likely temporary” while metadata verification fails
- never run installs or destructive commands
