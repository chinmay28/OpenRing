# Open Ring

![Open Ring](art/readme-banner.jpg)

An Android app, and a desktop server, that reads a smart ring with no cloud.
It is built on the [open_oura](https://github.com/Th0rgal/open_oura) crates in
this fork, which it uses unchanged and merges from upstream now and then.
Design: [`DESIGN.md`](DESIGN.md). Notes for working here: [`CLAUDE.md`](CLAUDE.md).

**Status: phase 4.** The app finds the ring, pairs it or imports its key,
syncs it in the foreground, every 3 hours in the background and hourly on
the charger, and shows nights, trends, live heart rate, the ring and its
event log in a web client embedded in the engine. It exports its database
(saved on the phone or shared) and restores from an export,
keeps the ring's key sealed with an Android Keystore key, copies its data to
a HomeAPI server and restores the ring from it. Or the phone can be a thin
client of `openring serve` on a computer that syncs the ring instead.
Tried on a Ring 4: it pairs, syncs and streams live heart rate.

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
# prints a login link and the token; then:
curl -H "Authorization: Bearer $TOKEN" localhost:8788/api/ring
curl -X POST -H "Authorization: Bearer $TOKEN" localhost:8788/api/ring/sync
```

`openring serve` prints a `/_login?token=…` link that opens the web client in
a desktop browser. The token is kept in the data directory (`server.token`,
0600) so it survives restarts; `openring token` prints it (`OPENRING_SECRET`
overrides it). To use the server from the app, listen beyond loopback
(`--host 0.0.0.0`, on a network you trust: LAN, VPN, Tailscale) and, on the
app's first screen, "Use a server" with its address and token. The phone then
shows the server's pages and runs nothing itself; Settings switches back in
one tap. API:

| | |
|---|---|
| `GET /api/health` | version, upstream commit, API level |
| `GET /api/ring` | device, battery, event totals, link and sync state |
| `POST /api/ring/sync`, `GET /api/ring/sync` | start a sync (202, 409 while running); its status |
| `GET /api/stress` | daytime stress and recovery by day, resilience over 14 days |
| `GET /api/vo2max` | VO2 max: measured (Health Connect) or estimated from resting heart rate |
| `GET /api/nights`, `GET /api/nights/{id}` | nights with their series, stages (the ring's, or estimated), scores and blood oxygen; daytime naps apart from them, sleep by the day, and what is available |
| `GET /api/events` | the ring's events: counts by kind and the newest 100 |
| `GET /api/live/hr` | live heart rate (server-sent events) |
| `GET /api/activity` | activity by the quarter hour, workouts, steps by the hour (each estimate and their average) |
| `GET /api/body` | weights over time: Health Connect's measurements, and the ring profile's |
| `PUT`/`DELETE /_engine/health` | Health Connect's workouts, weights, distance and active calories (the shell) |
| `PUT`/`DELETE /_engine/phone-steps` | the phone's step count by the hour (the shell, from Health Connect) |
| `GET`/`PATCH /api/ring/features`, `POST /api/ring/features/read` | the ring's measurements: as last read, switched, read now |
| `POST /api/ring/factory-reset` | wipe the ring (its serial typed back to confirm) |
| `POST /_engine/factory-reset` | the first screen's reset of a ring that won't pair (shell only) |
| `POST /api/data/redecode` | decode stored events again |
| `POST /api/data/export`, `GET /api/data/export/{name}` | a consistent copy of the database, and its download |
| `POST /api/data/import` | an export, as the request's body: its records added to the database |
| `POST`/`GET`/`DELETE /api/data/oura` | Oura's account data export, as the request's body: its nights and daily scores kept beside the ring's; what is kept; forget it |
| `GET`/`PUT`/`DELETE /api/homeapi`, `POST /api/homeapi/push` | the HomeAPI copy |
| `POST /_engine/restore` | set the ring up from HomeAPI (shell only) |
| `GET /_engine/status` | health and the relay's state (shell only) |
| `GET`/`PUT /_engine/ring` | which ring to connect to (shell only) |
| `PUT`/`DELETE /_engine/key` | the ring's auth key, never read back (shell only) |
| `GET /_engine/link` | the BLE relay WebSocket (shell only) |

## The web client

`web/` (Vite, React, TypeScript) is the dashboard: Night, Activity, Trends,
Live, Ring (with its measurements and Advanced: re-decode, factory reset) and
Settings. A release engine embeds `web/dist`; build the web first.

```bash
cd openring/web
npm ci && npm test && npm run build
OPENRING_ENGINE=http://127.0.0.1:8788 npm run dev   # proxies /api to a running engine
```

## The Android app

`android/` is a thin Kotlin shell around the engine, as CountRoster's is:

- `:core` (plain Kotlin, JVM-tested): the relay's wire format and state
  machine (`RelayWire`, `RelayClient`, `RelayLink`), the launcher contract
  (`EngineCommand`, `Ready`, `EngineProcess`), the engine's HTTP client and
  `SyncRunner`, and the first screen's pages (`SetupFlow`). `RealEngineTest`
  runs the real engine through all of it, with a fake GATT playing a
  scripted ring.
- `:app`: `RingGatt` (Android's `BluetoothGatt`), the first screen (a welcome page, then a
  page a task: companion device pairing, pair a ring or import its key,
  reset it, restore from an export or HomeAPI, use a server),
  `MainActivity` (a WebView locked to the engine's origin, or to a server's
  in server mode), `SyncWorker` (every 3 hours, hourly on the charger) and
  `KeystoreSeal` (the ring's key, sealed with a Keystore key).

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

## Releases

`.github/workflows/openring-release.yml` publishes `openring-android.apk` and
`openring-linux-{amd64,arm64}` (each with a `.sha256`) when a commit on `main`
builds a version that `CHANGELOG.md` has a `## <version>` section for.

## Version

`vYEAR.MONTH.<commit count>`, from `scripts/version.mjs`:
`env $(node scripts/version.mjs --cargo-env) cargo build --release`.

## License

`openring/` is AGPL-3.0-only ([`LICENSE`](LICENSE)); the upstream crates it
uses are MIT, and keep their own license (`../NOTICE`). An Open Ring build is
the two combined, and is distributed under the AGPL. Running a modified
`openring serve` for other people means offering them its source (AGPL §13).
Contributions run through the [CLA](CLA.md); why, and the rule that every
shipped dependency is permissive (`licenses/`, checked in CI, which also
writes the third-party notices the Settings page links):
[`LICENSING.md`](LICENSING.md).

```bash
cd openring/licenses && go test ./... && go run . check
```
