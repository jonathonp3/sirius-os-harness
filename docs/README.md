# Sirius OS Harness documentation

Current repository:

```text
https://github.com/jonathonp3/sirius-os-harness
```

- [Sanitized multi-PC handoff template](HANDOFF.md)
- [Prerequisites and host setup](prerequisites.md)
- [llama.cpp and systemd setup](llama-service.md)
- [Performance and model comparison](performance.md)
- [Fleet context profiles](fleet-context.md)
- [Installation](install.md)
- [Install from scratch and update](setup-from-scratch.md)
- [Rebuilding and testing llama.cpp safely](llama-upgrade.md)
- [Running an agent in an isolated repository](repo-runner.md)
- [Headless runs](headless.md)
- [GitHub workflow: validated branch to draft PR](github-workflow.md)
- [Permission profiles and repository Git access](permission-profiles.md)
- [Orchestrator journal and recovery](orchestrator-journal.md)
- [Orchestrator integration and questions](orchestrator-workflow.md)
- [Features](features.md)
- [Provider manager and current app state](provider-manager.md)
- [Optional remote providers](remote-providers.md)
- [Models and providers](models.md)
- [Document RAG: indexing and retrieval design](document-rag.md)
- [Session sync and sharing](session-sync.md)
- [Verification and routing](verification-routing.md)
- [Worker pool](worker-pool.md)
- [Worker agent](worker-agent.md)
- [Build and release process](build-and-release.md)
- [Tunables and rebuilds](tunables.md)
- [Custom themes (GTK)](custom-themes.md)
- [Theme testing](theme-testing.md)
- [How skills are implemented](skills-implementation.md)
- [Direct tool-provider spike](direct-tools-spike.md)
- [Custom themes (Electron)](custom-themes-electron.md)
- [Automatic updates](updates.md)
- [Gearlever releases and updates](gearlever-releases.md)
- [Vega task prompt templates](../prompt-templates/README.md)
- [Troubleshooting](troubleshooting.md)

These docs describe the current apps:

| Product | Directory | Provider mode |
| --- | --- | --- |
| Altair | `apps/altair/` | remote APIs |
| Deneb | `apps/deneb/` | remote APIs |
| Vega | `apps/vega/` | local llama.cpp |
| Lyra | `apps/lyra/` | local llama.cpp |
