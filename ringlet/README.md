# Ringlet

An Android app, and a desktop server, that reads a smart ring with no cloud.
It is built on the [open_oura](https://github.com/Th0rgal/open_oura) crates in
this fork, which it uses unchanged and merges from upstream now and then.
Design: [`DESIGN.md`](DESIGN.md). Notes for working here: [`CLAUDE.md`](CLAUDE.md).

**Status: phase 1, the engine.** No app or web client yet.

## The engine

`engine/` is the open_oura crates behind a local HTTP API:

```
Android shell ── WebSocket /_engine/link (BLE relay) ──┐
                                                       ├─ ringlet-engine ─ OuraClient ─ oura-store (SQLite)
web client ───── HTTP /api ────────────────────────────┘
```

- **`ringlet-engine`**: the phone's engine. The Android shell starts it with a
  secret, reads its `RINGLET_ENGINE_READY {"port":…}` line, and relays BLE
  for it. Writes go down the socket; the ring's notifications come back up.
- **`ringlet serve`** (feature `ble`): the same engine on a desktop, reaching
  the ring over btleplug.

```bash
cd ringlet
cargo test
cargo build --features ble
./target/debug/ringlet serve --key-file key.hex --address A0:38:F8:xx:xx:xx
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

## Version

`vYEAR.MONTH.<commit count>`, from `scripts/version.mjs`:
`env $(node scripts/version.mjs --cargo-env) cargo build --release`.

## License

`ringlet/` is AGPL-3.0-only ([`LICENSE`](LICENSE)); the upstream crates it
uses are MIT.
