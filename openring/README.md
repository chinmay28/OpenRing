# Open Ring

![Open Ring](art/readme-banner.jpg)

An Android app, and a desktop server, that reads a smart ring with no cloud.
It is built on the [open_oura](https://github.com/Th0rgal/open_oura) crates in
this fork, which it uses unchanged and merges from upstream now and then.
Design: [`DESIGN.md`](DESIGN.md). Notes for working here: [`CLAUDE.md`](CLAUDE.md).

**Status: phase 2, the Android shell.** The app finds the ring, pairs it or
imports its key, and syncs it in the foreground and every 3 hours in the
background. It shows a native ring screen; the dashboard (web client) is
phase 3. It hasn't been tried on a real ring yet.

Open Ring is an independent project, not made or endorsed by Oura Health.

## The engine

`engine/` is the open_oura crates behind a local HTTP API:

```
Android shell ── WebSocket /_engine/link (BLE relay) ──┐
                                                       ├─ openring-engine ─ OuraClient ─ oura-store (SQLite)
web client ───── HTTP /api ────────────────────────────┘
```

- **`openring-engine`**: the phone's engine. The Android shell starts it with a
  secret, reads its `OPENRING_ENGINE_READY {"port":…}` line, and relays BLE
  for it. Writes go down the socket; the ring's notifications come back up.
- **`openring serve`** (feature `ble`): the same engine on a desktop, reaching
  the ring over btleplug.

```bash
cd openring
cargo test
cargo build --features ble
./target/debug/openring serve --key-file key.hex --address A0:38:F8:xx:xx:xx
# prints the bearer token; then:
curl -H "Authorization: Bearer $TOKEN" localhost:8788/api/ring
curl -X POST -H "Authorization: Bearer $TOKEN" localhost:8788/api/ring/sync
```

API (phase 1):

| | |
|---|---|
| `GET /api/health` | version, upstream commit, API level |
| `GET /api/ring` | device, battery, event totals, link and sync state |
| `POST /api/ring/sync`, `GET /api/ring/sync` | start a sync (202, 409 while running); its status |
| `GET /_engine/status` | health and the relay's state (shell only) |
| `GET`/`PUT /_engine/ring` | which ring to connect to (shell only) |
| `PUT`/`DELETE /_engine/key` | the ring's auth key, never read back (shell only) |
| `GET /_engine/link` | the BLE relay WebSocket (shell only) |

## The Android app

`android/` is a thin Kotlin shell around the engine, as CountRoster's is:

- `:core` (plain Kotlin, JVM-tested): the relay's wire format and state
  machine (`RelayWire`, `RelayClient`, `RelayLink`), the launcher contract
  (`EngineCommand`, `Ready`, `EngineProcess`), the engine's HTTP client and
  `SyncRunner`. `RealEngineTest` runs the real engine through all of it, with
  a fake GATT playing a scripted ring.
- `:app`: `RingGatt` (Android's `BluetoothGatt`), the first screen (companion
  device pairing, pair a reset ring or import a key), the ring screen, and
  `SyncWorker`.

```bash
openring/scripts/build-android.sh            # engine for arm64-v8a + x86_64, then assembleDebug
openring/scripts/build-android.sh :core:test :app:testDebugUnitTest
cd openring/android && ./gradlew --no-daemon -PcoreOnly :core:test   # no SDK needed
```

`build-android.sh` needs rustup, an Android SDK with an NDK, node and a JDK 17+.

## Artwork

`art/icon.png` and `art/banner.png` are the masters. Everything else (the
launcher icon, the first screen's hero, the banner above, the store icon) is
derived by `icons/`:

```bash
cd openring && go run -C icons . -root ..   # after changing the artwork
cd openring/icons && go test ./...          # fails if a derived image is stale
```

## Upstream

`.github/workflows/upstream-sync.yml` merges upstream open_oura's `main` once
a week into the `upstream-sync` branch and opens a PR for it (merge it with a
merge commit). A conflicting merge fails the run, which lists the files to
resolve by hand.

## Version

`vYEAR.MONTH.<commit count>`, from `scripts/version.mjs`:
`env $(node scripts/version.mjs --cargo-env) cargo build --release`.

## License

`openring/` is AGPL-3.0-only ([`LICENSE`](LICENSE)); the upstream crates it
uses are MIT, and keep their own license (`../LICENSE`). An Open Ring build is
the two combined, and is distributed under the AGPL.
