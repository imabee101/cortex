# Cortex client release runbook

This repository is the client. The server it talks to (`cortex-api`, the inference engine, the edge, Postgres) is built, deployed and documented in `imabee101/cortex-engine` (`deploy/RUNBOOK.md` there). The server code as it last stood here is parked on the `legacy/server` branch.

## Pins

- Rust `1.94.0` (`rust-toolchain.toml`); dependencies by committed `Cargo.lock`; build with `--locked`.

## Release and deploy

One workflow, `.github/workflows/ci.yml`, picks its behaviour from the event. Pull requests and merges run `gates` (compile check, audit, brand and secret scan, changed paths); `ci-ok` is the single required check and native auto-merge waits on it. A merge to `main` that changed client paths (`crates/`, `prod/`, `third_party/`, `bin/`, `.cargo/`, `Cargo.*`, `rust-toolchain.toml`) then builds the four platforms once (Windows is cross-built on Linux with `cargo-xwin`; its proto helper is Unix-only, so it cannot build or test natively), and `publish` tags `v<version>-build.<run number>` on that commit and creates a pre-release with the artifacts, `SHA256SUMS` and a provenance attestation. The binary is stamped with the plain `<version>` (`--version` adds the commit), never the `-build.N` id: the updater's stable channel rejects pre-release versions, so the feed serves the same bytes as `cortex-<version>-<platform>` with `<version>` in `stable`. A merge that changed no client path builds and publishes nothing, so build numbers can skip. Release builds keep third-party crates in `rust-cache` and the workspace crates in `sccache` (GitHub cache backend, content-addressed), so only changed crates recompile; the final link and thin LTO always run. The version is computed from tags in the run (newest `vX.Y.Z`, patch bump, `minor`/`major` label on the merged PR raises it); nothing is committed.

Every published build then ships with no manual step: `deploy` runs on the self-hosted runner (label `cortex-prod`, user `cortex-deploy`, `production` environment limited to `main`): it checks all four platforms against `SHA256SUMS`, copies them into `/opt/cortex/dist` as `.part` then renames, then writes `/opt/cortex/dist/stable` last. It verifies through `https://llm.imabee.com/cli`: served sizes, byte ranges, changelog, install scripts, and the previous build running `cortex update` to the new one. Any failure restores the previous `stable`, and nothing is promoted; re-run the failed job once the cause is fixed. After a good deploy, `promote` tags `v<version>` on the commit and republishes the same bytes as the latest release, so the next build's version starts from it. The runner writes only `/opt/cortex/dist`, which `cortex-deploy` owns; it never touches the server. Nothing is released from a workstation.

`sudo deploy/install.sh` seeds the feed once (install scripts, changelogs, the runner unit) on a host cortex-engine's `deploy/host/install.sh` has provisioned; it does not publish clients. The runner lives in `/var/lib/cortex-deploy/runner` (unpacked from the actions/runner release, hash-checked) and runs as `deploy/cortex-runner.service`. To register or replace it: `sudo -u cortex-deploy ./config.sh --unattended --url https://github.com/imabee101/cortex --token <token> --name cortex-prod-1 --labels cortex-prod --replace`, with a token from `gh api -X POST repos/imabee101/cortex/actions/runners/registration-token --jq .token`, then `systemctl enable --now cortex-runner`. Only `main` reaches it; fork code never does.

Clients install and update from the same host: `curl -fsSL https://llm.imabee.com/cli/install.sh | bash` puts the build in `~/.cortex/downloads`, links `~/.cortex/bin/{cortex,cortex-agent}`, edits the shell rc `PATH`, and `cortex update` repeats it. `/cli/stable` reports the contents of `<dist>/stable`, falling back to `CORTEX_API_RELEASE_VERSION` when that file is absent. Only exact install-script names, `cortex-<version>-<platform>[.exe][.zst|.gz]` and `changelogs/<version>.external.{md,json}` are served from `CORTEX_API_DIST_DIR` (default `/opt/cortex/dist`). Platforms: `linux-x86_64`, `linux-aarch64`, `macos-aarch64`, `windows-x86_64`.

## Check

- `curl -s https://llm.imabee.com/cli/stable` prints the version clients update to.
- `curl -sI https://llm.imabee.com/cli/cortex-<version>-linux-x86_64.zst` is 200 with the artifact's size.

## Rollback

Write the previous version into `/opt/cortex/dist/stable`; its binaries stay in `/opt/cortex/dist` (the newest three builds are kept).
