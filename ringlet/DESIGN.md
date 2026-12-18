# Ringlet — design

An Android app for the ring, built on this fork of
[open_oura](https://github.com/Th0rgal/open_oura) the same way CountRoster and
SAND Vault are built on their servers: a thin Kotlin shell, an on-device engine
running the project's own code, a web client in a WebView, the
`vYEAR.MONTH.<commit count>` version, and the developer badge. Upstream changes
are merged into the fork now and then without conflicts.

"Ringlet" is a working name. The app must not use Oura's name, logo or look.
Screens: [`design/screens.html`](design/screens.html), PNGs in
[`design/renders/`](design/renders).

## 1. Constraints from upstream

| Fact (from the repo) | What it means for the app |
|---|---|
| Everything is Rust: `oura-protocol` (pure), `oura-link` (`Transport` + `OuraClient`), `oura-analysis`, `oura-store` (rusqlite). | The engine is Rust. A Go engine would need cgo or a rewrite, and a rewrite would end upstream merges. Go stays for tooling only, if anywhere. |
| `Transport` has two methods: `write(&[u8])` and `subscribe() -> broadcast::Receiver<Vec<u8>>`. | This is the seam. On desktop it is `btleplug`; on Android the shell owns the GATT connection and relays frames. No upstream code changes. |
| `btleplug` on Android needs JNI and a Java support library. | Don't use it there. Android's `BluetoothGatt` in Kotlin is the reliable path, and also handles bonding, Companion Device association and background rules. |
| Scores (readiness, sleep, activity) are only partly ported. The hypnogram needs Oura's SleepNet model, which can't ship. Gen3 rings report stages themselves (`sleep_phase_data`). | The UI is metric-first. Each metric is driven by what the engine says it can compute. Scores appear as "pending" until upstream ports them; a merge turns them on. Proprietary models are never bundled. |
| `oura-store` stores raw events losslessly and supports `redecode`. | Merging a new upstream decoder improves old data: the engine runs `redecode` when `decoder_version` changes. |
| `factory-reset`, RData start and flight mode are destructive or leave the ring sampling. | They go under Ring → Advanced with a typed confirmation. RData start isn't exposed (upstream doesn't expose it either). |

## 2. Architecture

```
┌──────────── Android app (Kotlin, apps: :core + :app) ───────────┐
│ SetupActivity   MainActivity (WebView) ── http://127.0.0.1:port │
│ RingLink: BluetoothGatt, CompanionDeviceManager, bonding        │
│ SyncWorker (WorkManager) + foreground service while syncing     │
└──────┬─────────────────────────────────────▲────────────────────┘
       │ exec, env secret, stdin/stdout      │ BLE frames (relay)
┌──────▼─────────────────────────────────────┴────────────────────┐
│ ringlet-engine (Rust, jniLibs/<abi>/libringlet_engine.so)       │
│  RelayTransport: impl oura_link::Transport over the relay       │
│  OuraClient → oura-store (SQLite in files/engine) → analysis    │
│  HTTP: /api/* (the web client)   /_engine/* (shell only)        │
│  serves the embedded web bundle                                 │
└─────────────────────────────────────────────────────────────────┘
```

Same desktop binary, `ringlet serve`: it uses `BtleplugTransport` and the same
web client, so a Linux box by the bed can sync the ring and serve the dashboard.
That is phase 3, and it is the "Connect to a server" mode from CountRoster.

### Launcher contract (as in CountRoster's `cmd/engine`)

- Flags: `--data <dir> --port 0 --tz <IANA>`. `RINGLET_ENGINE_SECRET` is in the
  environment.
- The engine prints one `RINGLET_ENGINE_READY {"port":…,"api":N}` line and
  exits on stdin EOF.
- Every route is behind the per-launch secret: a cookie for the WebView, a
  bearer token for the shell. Any app on the phone can reach a loopback port.

### BLE relay

The shell connects to the engine on loopback with the bearer secret. It opens
`/_engine/link` as a WebSocket and sends framed messages:

| Direction | Message |
|---|---|
| shell → engine | `notify <bytes>` (each GATT notification), `state connected/disconnected`, `mtu n` |
| engine → shell | `write <bytes>`, `connect <address>`, `disconnect` |

`RelayTransport::write` sends `write` and waits for the GATT write callback.
`subscribe()` hands out a receiver on a `broadcast` channel that the `notify`
messages feed. The upstream `transact` timing (quiet windows) runs unchanged.

Why not JNI into a `cdylib`: it would give the family's second engine a different
shape, make testing harder (the relay can be faked with a plain socket in
`cargo test`), and put a crash in Rust into the app process.

### Engine API (frozen like CountRoster's, pinned by tests)

- `GET /api/health` → `{version, upstream_rev, api_level}`
- `GET /api/capabilities` → the metrics this build can compute and their
  status (`ready`, `pending_upstream`, `needs_ring_support`)
- `GET /api/nights/:date`, `GET /api/trends?metric=&range=`
- `GET /api/ring`, `POST /api/ring/sync`, `PATCH /api/ring/features`
- `GET /api/live/hr` (server-sent events; closing the stream sends the ring OFF)
- `POST /api/data/export`, `POST /api/data/redecode`
- `/_engine/link`, `/_engine/pair`, `/_engine/key` (import/export; never
  through `/api`)

All of this is in a new `ringlet-engine` crate, as small components with narrow
contracts:

| Component | Contract | Tested with |
|---|---|---|
| `relay` | `RelayTransport: Transport` | an in-memory socket pair, replayed captures |
| `sync` | `Syncer::run(&OuraClient, &Store) -> SyncReport`; resumable at the store cursor | the upstream fake transport + captured packets |
| `nightly` | `Night::compute(&Store, date, window) -> Night`, pure over the store | fixtures |
| `caps` | `Capabilities::of(build, ring)` | a table test |
| `api` | HTTP handlers only, no domain logic | golden JSON (the contract) |
| `keyvault` | key at rest (wrapped with an Android Keystore key the shell passes in) | round-trip tests |

## 3. Repository layout: everything of ours lives where upstream never writes

```
oura/                    fork of Th0rgal/open_oura
├─ crates/ docs/ tools/  upstream, never edited here
├─ Cargo.toml            upstream workspace, never edited
├─ README.md CLAUDE.md   upstream; ours lives in ringlet/
├─ .github/workflows/    ours only (upstream has no .github)
│    ringlet-ci.yml  ringlet-release.yml  upstream-sync.yml  dco.yml
└─ ringlet/
   ├─ Cargo.toml         its own workspace; path deps on ../crates/*
   ├─ engine/            ringlet-engine (lib) + bins: engine, ringlet
   ├─ web/               Vite + React client (CountRoster's stack and tokens)
   ├─ android/           :core (plain Kotlin rules, JVM-tested) + :app (glue)
   ├─ brand/             icon.png, dev_badge.png, dev_badge_full.png
   ├─ scripts/           version.mjs, build-android.sh, licenses.mjs
   ├─ CHANGELOG.md  DESIGN.md  CLAUDE.md  LICENSING.md  CLA.md
```

Because `ringlet/` has its own Cargo workspace, a merge never conflicts on the
root `Cargo.toml` or `Cargo.lock`. If an upstream change to a crate's API breaks
the engine, CI on the sync PR shows it.

## 4. Pulling from upstream

- Remote `upstream` = `https://github.com/Th0rgal/open_oura`. `main` is ours.
- **Merge, never rebase.** Rebasing would rewrite commit counts that releases
  already shipped. A merge only adds commits, so the version keeps rising.
- `upstream-sync.yml` runs weekly (and on demand). It fetches upstream; if there
  is anything new, it merges into `upstream-sync/<date>` and opens a PR. The PR
  body lists the new upstream commits and touched crates, and flags any change
  to `Transport`/`OuraClient`/`Store` signatures.
- CI on that PR runs upstream's `cargo test`, the engine suites, the web tests
  and the Android JVM tests. A decoder change also runs `redecode` against the
  fixture DB and diffs the nightly output.
- The fork keeps no patches to upstream files. A fix we need goes upstream as a
  PR from a topic branch. If we can't wait, it goes in `ringlet/` (a wrapper or
  a local decoder), not in `crates/`.
- **DCO:** `dco.yml` checks only commits that aren't reachable from
  `upstream/main`. Upstream commits aren't ours to sign off, and the sync PR
  would always fail otherwise. Every commit of ours is `git commit -s`.
- The engine reports the upstream commit it was built from
  (`git merge-base HEAD upstream/main`, stamped at build). Settings → About shows it.

## 5. Versioning (as in CountRoster)

`vYEAR.MONTH.<commit count>`. YEAR.MONTH comes from HEAD's committer date in UTC;
the patch is `git rev-list --count HEAD`, upstream commits included (213 at
the start of phase 1, so the first builds are `v2026.12.2xx`). `ringlet/scripts/version.mjs` is the only
place the version is worked out:

- `--cargo-env` sets `RINGLET_VERSION` for the engine's `env!`.
- Vite's `define` puts it into the web bundle.
- Gradle reads `--all` for `versionName`/`versionCode`, as `sand-version.gradle.kts` does.

A shallow clone reports patch 0. Release checkouts use `fetch-depth: 0`. A push
to `main` whose version has a `## vX` heading in `ringlet/CHANGELOG.md` releases:
the signed APK (`RINGLET_ANDROID_*` or the shared `ANDROID_KEYSTORE_*` secrets)
plus `ringlet-linux-arm64`.

## 6. Brand and developer badge

- Own icon: a ring seen at an angle on a night plate, with the family teal. It
  is generated to every size by the SandHarbor `sand-icons` approach (one
  artwork, `make icons`, a test fails on drift).
- The developer badge is CountRoster's `dev_badge.png` / `dev_badge_full.png`. It
  sits in the web client's header, on the first screen and in About. A tap shows
  the three-second full-screen flash. `DevFlash` (`:core`) is copied verbatim
  with its test against `ringlet/web/src/styles.css`. If it changes a third
  time, it moves to a small shared module.

## 7. Android specifics

- **Pairing.** `CompanionDeviceManager.associate` with a name filter. This gives
  background BLE and no location permission on Android 12+. Bonding is
  encrypted, as upstream's Windows path requires. Then pair (new key), or
  import a key.
- **Key at rest.** Stored in the engine's data dir, wrapped with an Android
  Keystore AES key. Export needs device credentials.
- **Background sync.** A `SyncWorker` runs every 3 hours and on charger
  connect. It starts a short foreground service (type `connectedDevice`) while
  draining. The drain resumes at the store cursor, so a sync that gets killed
  loses nothing.
- **Time.** The engine takes `--tz` and embeds tzdata. The shell restarts it on
  a timezone change, as CountRoster does. The ring clock is aligned
  (`sync_time`) on every sync.
- **Live HR.** Server-sent events. When the stream closes, the screen leaves or
  the app goes to the background, the engine sends the OFF. Teardown is part of
  the operation, as upstream says.

## 8. Licensing

Upstream is MIT, and so are its crates. `ringlet/` is under whatever
CountRoster's `LICENSING.md` is (AGPL-3.0-only with a CLA and a permissive-deps
check), which MIT code can be combined with. `licenses.mjs` adds a Cargo pass
(`cargo metadata`) to the npm and Gradle passes. No proprietary model or
decompiled material is ever committed (upstream's `.gitignore` already covers
it).

## 9. Phases

1. **Engine skeleton** (done): `RelayTransport` and the sync and store wiring.
   Health, ring and sync API. `ringlet serve` with btleplug on Linux for
   testing. See `engine/` and `CLAUDE.md`. The relay runs over a WebSocket
   at `/_engine/link`, as designed. Two things were moved to later phases:
   wrapping the key with an Android Keystore key (phase 2; until then it is a
   0600 file in the app's private storage) and the `upstream-sync` workflow
   (phase 3; `dco.yml` already skips upstream's commits, and `ringlet-ci.yml`
   runs upstream's suite as well as ours).
2. **Android shell:** pairing, the relay, `SyncWorker`, version, badge, icon.
   Screens: first screen, Ring, Settings.
3. **Night, Trends and Live**, driven by capabilities. The `upstream-sync`
   workflow and release.
4. Server mode (a Linux box syncs; the phone is a thin client), and scores as
   upstream ports them.
