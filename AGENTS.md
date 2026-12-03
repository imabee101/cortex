# Cortex

Fork of the upstream harness. cortex-api is our server and implements what the harness expects from its own server, under our name. It lives in the cortex-engine repository (`/home/imma/projects/cortex-engine`) with the inference engine and the host deployment; this repository is the harness only. This file is the only project instruction. The README is the overview.

The engine, cortex-api, and the harness have to agree. The API bends to the harness and translates between them. No shims, bolt-ons, or hardcoding. A request we cannot serve, or have no infrastructure for, is rejected by the API. Do not edit the harness to hide that.

In production, a setting the client expects from the API is implemented on the API in the form the client already accepts. Translate it for the engine when the server needs a different form. Leave the harness unchanged. Do not hardcode that setting or stand in a manual setup step for it. Reasoning levels and search are examples, not the whole list: the same rule applies to every other setting the client reads from the API.

Edit the harness only to rebrand it or point it at us. Any other harness change needs a direct yes, discussed first. A nearby sentence is not a yes. It also needs evidence the original authors would have made that change to fit a 9B model as a first-class citizen. Suggest it only as a last resort.

Make the trio stable, then take a baseline, then improve the 9B frontier experience by optimizing prompts. Do not ship an unreliable change, or one whose complexity can break the trio.

## Layout

- Harness: `crates/codegen`. Binary crate `cortex-pager-bin`, shipped as `cortex`. Client state is `~/.cortex`.
- API: `cortex-api`, in cortex-engine (`cortex-api/`). The schemas it implements are `prod/mc/cli-chat-proxy-types`, which cortex-engine carries a copy of as `cortex-api/proxy-types`.
- Engine: unit `cortex-engine` on `127.0.0.1:8080`, built from cortex-engine. Embeddings unit `cortex-embed` on `127.0.0.1:8081`.
- Public host `https://llm.imabee.com` (`cortex-edge`). cortex-api on `127.0.0.1:8787`. Postgres on `127.0.0.1:5432`.

## Build and test

This machine: 62 GB RAM, no swap, one RTX 4090. Uncapped builds have taken the desktop down. One build or test at a time, never during a benchmark. Budget: two llama-servers ~14 GB, containers 22 GB (`tbench.slice`, MemoryMax=22G), one build 12 GB, desktop ~14 GB. MGLRU `min_ttl_ms` stays 0.

`systemd-run --user --scope -p MemoryMax=12G -p MemorySwapMax=0 nice cargo <cmd> -j 8 ...`

Rust is pinned in `rust-toolchain.toml`. Pass `--locked`. `protoc` is `bin/protoc` or `$PROTOC`. The root `Cargo.toml` is generated; edit the crate manifest. Build one crate, not the workspace.

```sh
cargo check -p cortex-pager-bin --locked
```

Harness crates are compile-checked, not linted. The API's lint and tests run in cortex-engine.

Run the TUI from source with `cargo run -p cortex-pager-bin`. `cargo build -p cortex-pager-bin --release` writes `target/release/cortex-pager`.

## Live

`curl -s https://llm.imabee.com/healthz` and `/readyz` return 200. `/readyz` needs Postgres. `journalctl -u cortex-api` is one line per request. A line with prompt or completion text is a defect.

Web search is off until `/etc/cortex/cortex-api.env` holds `CORTEX_API_BRAVE_TOKEN`. Put it there with `secd`, then `systemctl restart cortex-api`. With the token, settings advertise `web_search_model`.

A merge to `main` builds the client, publishes it to the update feed, and promotes it. Do not release the client from a workstation. Roll the client back by writing the previous version into `/opt/cortex/dist/stable`. cortex-api and the engine are released from cortex-engine (`deploy/install-api.sh`, `deploy/install.sh`).

## Baseline

Not until the trio is stable. Do not delete scripts or evals. Data is `~/data/cortex-tbench`. `eval/tbench/baseline.sh <label> <binary> [task ...]` runs it and `eval/tbench/watch.sh <job dir>` exits on a fault of ours. One agent on the model. Excluded: chess-best-move, code-from-image, extract-moves-from-video, path-tracing.
