# Rebuilding and testing llama.cpp safely

A newer llama.cpp is not automatically a faster llama.cpp. On 2026-12-12,
commit `a48159c` decoded this machine's Qwen4 IQ3 model at **14 tok/s** where
`cbd157412` did **70 tok/s** — same flags, same model, same GPU. A commit that
is newer, passes upstream CI, and builds cleanly can still halve or fifth the
throughput, or fail to load the model at all.

So an upgrade is a change that gets measured before it is kept. This page is
the procedure: build the candidate next to the running build, stop the service,
measure it, and either swap or walk away.

## Known-good pin

| | |
| --- | --- |
| commit | `cbd157412` (`1.1.1-dev`, build 13201) |
| verified on | RX 9060 XT (RDNA4), Vulkan, Qwen4-35B IQ3_XXS, 32k ctx |
| measured | decode ~70 tok/s, prefill ~960 tok/s warm |

A newer commit may be better. Treat it as a candidate until step 5 says so.

## The rules

1. **Never build into `build/` while the service is running.** `build/` holds
   the libraries the live server has mapped; replacing them under it crashes
   the next request. Candidates go in `build-candidate/`.
2. **Only one model instance fits the card.** Stop the service before testing
   a candidate; a second instance on another port will fail to allocate.
3. **Measure decode tok/s.** That is the number that regressed last time;
   prefill matters for long prompts, but decode is what you feel.
4. Keep the previous binaries until the new ones have survived a real day.
5. Swap `bin/` directories, not build directories. A CMake build tree stops
   reconfiguring once it has been moved, and the service only needs
   `build/bin/llama-server` plus its libraries.

## 1. Record the baseline

The service is running the current build:

```bash
systemctl --user is-active llama-server
cd ~/.local/share/llama.cpp
git rev-parse HEAD

~/.local/bin/sirius-harness-health --bench --json | tee /tmp/llama-baseline.json
curl -fsS 127.0.0.1:8080/props \
  | jq '{model: .model_alias, n_ctx: .default_generation_settings.n_ctx, slots: .total_slots}'
```

Write down decode tok/s, prefill tok/s, and the commit. Do not rely on memory.

## 2. Build the candidate beside it

The service keeps running; nothing under `build/` is touched.

```bash
cd ~/.local/share/llama.cpp
git fetch origin
git checkout <candidate-commit>        # or origin/master

cmake -B build-candidate -DGGML_VULKAN=ON
cmake --build build-candidate -j"$(nproc)"
./build-candidate/bin/llama-server --version | head -2
```

## 3. Point the service at the candidate

The candidate must run through the same unit as production, otherwise the
comparison is not like-for-like: the unit's drop-ins supply the context size and
the slot count, and a hand-launched binary would ignore them.

```bash
systemctl --user stop llama-server

candidate="$PWD/build-candidate/bin"
cat > ~/.config/systemd/user/llama-server.service.d/99-candidate.conf <<EOF
[Service]
Environment=HARNESS_LLAMA_BINARY=$candidate/llama-server
Environment=HARNESS_LLAMA_LIBRARY=$candidate
EOF

systemctl --user daemon-reload
systemctl --user start llama-server
```

The absolute path is written at creation time, so this works regardless of the
home directory.

## 4. Confirm it is the same workload

```bash
for i in $(seq 1 60); do sleep 2; curl -fsS --max-time 2 127.0.0.1:8080/health && break; done
curl -fsS 127.0.0.1:8080/props \
  | jq '{model: .model_alias, n_ctx: .default_generation_settings.n_ctx, slots: .total_slots}'
```

These must match the baseline. Same model, same `n_ctx` per slot, same slot
count — if they differ, a drop-in did not apply and the numbers will not be
comparable.

If it never becomes healthy, read `journalctl --user -u llama-server -n 80`
before going further: allocation failure, unsupported model or a crash is
already a rejection.

## 5. Measure and decide

```bash
~/.local/bin/sirius-harness-health --bench --json | tee /tmp/llama-candidate.json
```

Compare against the baseline:

| result | action |
| --- | --- |
| decode within a few percent, or better | accept |
| decode worse by more than ~5–10% | reject |
| model fails to load, or `/props` differs | reject |
| prefill much worse, decode equal | judgement call: reject if long prompts are common |

The benchmark writes each run to
`~/.local/share/sirius-harness/llama-health.jsonl`, so the numbers survive the
terminal.

Also skim the load log for `assigned to device CPU` and flash-attention
warnings. Some are benign (this model always warns about depthwise conv), but a
new "Flash Attention over K/V rows … assigned to CPU" is a red flag — it has
appeared on builds that were still fast, so weigh it against the numbers, not
instead of them.

## 6a. Accept: swap the binaries

```bash
systemctl --user stop llama-server
mv build/bin build/bin-previous
mv build-candidate/bin build/bin
rm ~/.config/systemd/user/llama-server.service.d/99-candidate.conf
systemctl --user daemon-reload
systemctl --user start llama-server
curl -fsS 127.0.0.1:8080/health
```

The service loads `build/bin/llama-server`, so that swap is the whole change.
`bin-previous/` is the rollback; keep it until the new build has run a normal
day. `build-candidate/` can be removed afterwards: its binaries now live in
`build/bin/`, and a later `cmake --build build` will rebuild from the checked
out commit.

## 6b. Reject: walk away

```bash
systemctl --user stop llama-server
rm ~/.config/systemd/user/llama-server.service.d/99-candidate.conf
systemctl --user daemon-reload
systemctl --user start llama-server
rm -rf build-candidate        # optional; the live build was never touched
git checkout <previous-commit>
```

Because only the override drop-in pointed at the candidate, this is a normal
restart of the untouched production build.

## 7. Roll back a bad accepted upgrade

```bash
systemctl --user stop llama-server
mv build/bin build/bin-broken
mv build/bin-previous build/bin
systemctl --user start llama-server
```

Then `git checkout cbd157412` and rebuild at your leisure.

## 8. Record what happened

Append one line so the next upgrade starts from evidence:

```bash
printf '%s commit=%s decode=%s\n' \
  "$(date -Iseconds)" \
  "$(git rev-parse --short HEAD)" \
  "$(jq -r '.warm.decode_tps' /tmp/llama-candidate.json)" \
  >> ~/.local/share/sirius-harness/llama-upgrades.log
```

## Rebuilding on the worker (PC2)

Same procedure over SSH. Only the unit differs: it binds `0.0.0.0`, so a
candidate launched there is reachable from the LAN instead of loopback. Stop
the worker service first — two instances do not fit its card either.

## Restoring the pin

```bash
systemctl --user stop llama-server

cd ~/.local/share/llama.cpp
git checkout cbd157412
cmake -B build -DGGML_VULKAN=ON
cmake --build build -j"$(nproc)"

systemctl --user start llama-server
~/.local/bin/sirius-harness-health --bench
```

## Related

- [llama.cpp and systemd setup](llama-service.md)
- [Tunables and rebuilds](tunables.md)
- [Install from scratch and update](setup-from-scratch.md)
