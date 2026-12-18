# Open Ring — working in `openring/`

Open Ring is an Android app (and a desktop server) built on the open_oura crates
in this fork. Everything of ours lives in `openring/` and `.github/workflows/`;
the rest of the repository is upstream's. Design: `DESIGN.md`.

## Rules that keep upstream merges clean

- **Never edit upstream's files**: `crates/`, `docs/`, `tools/`, the root
  `Cargo.toml`/`Cargo.lock`, `README.md`, `CLAUDE.md`, `.gitignore`. A fix
  upstream needs goes to upstream as a PR; if we can't wait, work around it in
  `openring/` (a wrapper, or our own SQL against oura-store's schema with a
  test that pins it, as `engine.rs`'s `latest_battery` does).
- **Merge upstream, never rebase onto it.** The version's patch number is the
  repository's commit count, upstream's commits included; a rebase would
  rewrite numbers that shipped. The remote is
  `upstream = https://github.com/Th0rgal/open_oura.git`.
- `openring/Cargo.toml` is a separate workspace with path dependencies on
  `../crates/*`, so a merge never conflicts on a workspace or lock file.

## Every commit is signed off

`git commit -s`, with the trailer matching the author exactly
(`.github/workflows/dco.yml` checks every commit of ours, skipping upstream's).
In a fresh clone: `git config format.signOff true`.

## Commands (run in `openring/`)

```bash
cargo test                       # engine: unit, API contract, end-to-end launcher
cargo test --features ble        # also builds `openring` (btleplug; needs libdbus-1-dev on Linux)
cargo clippy --all-targets --features ble -- -D warnings
cargo fmt
env $(node scripts/version.mjs --cargo-env) cargo build --release   # a stamped build
./target/debug/openring serve --key-file key.hex --address <MAC>     # the engine on a desktop
```

Upstream's own suite: `cargo test --workspace` at the repository root.

Android (needs rustup, an Android SDK with an NDK, node, JDK 17+):

```bash
scripts/build-android.sh                                   # engine → jniLibs, then assembleDebug
scripts/build-android.sh :core:test :app:testDebugUnitTest :app:lintDebug
(cd android && ./gradlew --no-daemon -PcoreOnly :core:test) # :core alone, no SDK; RealEngineTest
                                                           # needs `cargo build` first, else it skips
```

Artwork (Go, standard library only):

```bash
go run -C icons . -root ..     # regenerate every derived image from art/
(cd icons && go test ./...)    # fails if a committed image is stale
```

## The engine (`engine/`)

One crate, small components with narrow contracts; `engine.rs` is the only
place they are composed (both binaries build exactly that).

| Module | Contract |
|---|---|
| `relay` | `RelayTransport: oura_link::Transport` over the shell's GATT connection; `ShellSession` for the shell's side |
| `relay::wire` | the relay's bytes, pinned by tests; mirrored by the Kotlin `RelayWire` |
| `link` | `Link::open(&RingConfig) -> Opened` (relay or btleplug); `Opened` is a `Transport` |
| `sync` | `run(&OuraClient, &Store, key, progress)`: upstream's `oura sync`, step for step |
| `jobs` | one sync at a time, with a status; the last success survives a failure |
| `data` | the data dir: `openring.sqlite`, `ring.json`, `ring.key` (0600) |
| `gate` | the per-launch secret: cookie (the page, `/api`) or bearer (the shell, everything) |
| `api` | handlers only, no decisions |
| `launcher` | flags, `OPENRING_ENGINE_SECRET`, the `OPENRING_ENGINE_READY {…}` line, exit on stdin EOF |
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

## The Android shell (`android/`)

`:core` is plain Kotlin and holds every decision; `:app` is Android glue.

| Piece | Contract |
|---|---|
| `RelayWire` | the Kotlin half of `relay::wire`; `RelayWireTest` pins the same bytes as the Rust tests |
| `RelayClient` | the shell's relay state machine: hello first, one write in flight, every write answered, link changes reported. Not thread-safe: one thread |
| `RelayLink` | keeps one WebSocket to the current engine's `/_engine/link`, with backoff; everything on its single-threaded executor (`post {}` for GATT callbacks) |
| `EngineCommand`, `Ready`, `EngineProcess` | the launcher contract with `launcher.rs`; change both together |
| `EngineClient`, `SyncRunner` | the shell's bearer calls; one sync start to end |
| `RingGatt` (`:app`) | `RelayClient.Gatt` over `BluetoothGatt`: bond, LE connect, MTU, CCCD, write with response; every callback posted to the relay thread, stale ones dropped by generation |
| `EngineHost` (`:app`) | one engine and one relay for the process; restarts on a timezone change |

Things to preserve:

- **No domain logic in Kotlin.** Protocol, sync and storage are the engine's.
- **The engine is built for bionic** (`*-linux-android`, NDK clang), not musl:
  bionic's syscalls are the ones Android's seccomp filter allows, and its
  `localtime` honours `TZ`.
- `RealEngineTest` and the engine's `fake::gen3_ring` are the same script;
  change both together.
- Images under `android/app/src/main/res/{mipmap-*,drawable-nodpi/hero.jpg}`
  and `art/readme-banner.jpg`, `art/store-icon-512.png` are generated: edit
  `art/icon.png`/`art/banner.png` or `icons/outputs.go`, never the outputs.

## Workflows

- `openring-ci.yml`: upstream's suite, the engine, the icons, and Android
  (`build-android.sh` with `:core:test`, `:app:testDebugUnitTest`, lint).
- `upstream-sync.yml`: weekly merge of upstream `main` into `upstream-sync`
  and a PR. Merge that PR with a merge commit, never squash or rebase.
- `dco.yml`: sign-off on our commits, upstream's skipped.

## Licensing

Upstream's crates are MIT. `openring/` is AGPL-3.0-only (`LICENSE`), as
CountRoster is; shipped dependencies must be permissive (MIT/BSD/Apache/ISC).
The root `LICENSE` is upstream's MIT notice and stays: MIT requires it to
travel with upstream's code. Open Ring builds combine the two and ship under
the AGPL.
