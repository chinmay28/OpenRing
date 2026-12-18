# Ringlet — working in `ringlet/`

Ringlet is an Android app (and a desktop server) built on the open_oura crates
in this fork. Everything of ours lives in `ringlet/` and `.github/workflows/`;
the rest of the repository is upstream's. Design: `DESIGN.md`.

## Rules that keep upstream merges clean

- **Never edit upstream's files**: `crates/`, `docs/`, `tools/`, the root
  `Cargo.toml`/`Cargo.lock`, `README.md`, `CLAUDE.md`, `.gitignore`. A fix
  upstream needs goes to upstream as a PR; if we can't wait, work around it in
  `ringlet/` (a wrapper, or our own SQL against oura-store's schema with a
  test that pins it, as `engine.rs`'s `latest_battery` does).
- **Merge upstream, never rebase onto it.** The version's patch number is the
  repository's commit count, upstream's commits included; a rebase would
  rewrite numbers that shipped. The remote is
  `upstream = https://github.com/Th0rgal/open_oura.git`.
- `ringlet/Cargo.toml` is a separate workspace with path dependencies on
  `../crates/*`, so a merge never conflicts on a workspace or lock file.

## Every commit is signed off

`git commit -s`, with the trailer matching the author exactly
(`.github/workflows/dco.yml` checks every commit of ours, skipping upstream's).
In a fresh clone: `git config format.signOff true`.

## Commands (run in `ringlet/`)

```bash
cargo test                       # engine: unit, API contract, end-to-end launcher
cargo test --features ble        # also builds `ringlet` (btleplug; needs libdbus-1-dev on Linux)
cargo clippy --all-targets --features ble -- -D warnings
cargo fmt
env $(node scripts/version.mjs --cargo-env) cargo build --release   # a stamped build
./target/debug/ringlet serve --key-file key.hex --address <MAC>     # the engine on a desktop
```

Upstream's own suite: `cargo test --workspace` at the repository root.

## The engine (`engine/`)

One crate, small components with narrow contracts; `engine.rs` is the only
place they are composed (both binaries build exactly that).

| Module | Contract |
|---|---|
| `relay` | `RelayTransport: oura_link::Transport` over the shell's GATT connection; `ShellSession` for the shell's side |
| `relay::wire` | the relay's bytes, pinned by tests; mirrored by the Kotlin `RelayWire` (phase 2) |
| `link` | `Link::open(&RingConfig) -> Opened` (relay or btleplug); `Opened` is a `Transport` |
| `sync` | `run(&OuraClient, &Store, key, progress)`: upstream's `oura sync`, step for step |
| `jobs` | one sync at a time, with a status; the last success survives a failure |
| `data` | the data dir: `ringlet.sqlite`, `ring.json`, `ring.key` (0600) |
| `gate` | the per-launch secret: cookie (the page, `/api`) or bearer (the shell, everything) |
| `api` | handlers only, no decisions |
| `launcher` | flags, `RINGLET_ENGINE_SECRET`, the `RINGLET_ENGINE_READY {…}` line, exit on stdin EOF |
| `fake` | a scripted ring behind a scripted shell, built from oura-link's captured packets |

Things to preserve:

- **Contracts change in pairs.** The relay wire format (bump `wire::VERSION`)
  and the launcher contract with the Kotlin shell; the API shapes with the web
  client (`tests/api.rs` pins them). Bump `version::API_LEVEL` whenever the
  API gains something a client may send or rely on.
- **`/_engine` is the shell's alone** (bearer only); the WebView's cookie
  reaches `/api` only. The key is written, never served.
- **oura-store's `Store` is not `Sync`**: a future holding it across an
  `.await` cannot be spawned. Run it on a blocking thread with
  `Handle::block_on`, as `engine::sync_once` does.
- **One GATT write in flight**, and a lost shell or ring fails pending writes
  at once. The drain commits each batch with its cursor, so a broken sync
  resumes.
- **Live streams and connections are torn down** after use: a connection
  left open costs the ring's battery.
- **Don't assert the stamped version string in a test.** An unstamped build
  says `v0.0.0`/`unknown`; a shallow clone makes `version.mjs` report patch 0.
- Never commit Oura's models, decompiled material, captures, databases or
  keys (upstream's `.gitignore` covers its paths; keep it that way here).

## Licensing

Upstream's crates are MIT. `ringlet/` is AGPL-3.0-only (`LICENSE`), as
CountRoster is; shipped dependencies must be permissive (MIT/BSD/Apache/ISC).
