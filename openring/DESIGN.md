# Open Ring — design

An Android app for the ring, built on this fork of
[open_oura](https://github.com/Th0rgal/open_oura) the same way CountRoster and
SAND Vault are built on their servers: a thin Kotlin shell, an on-device engine
running the project's own code, a web client in a WebView, the
`vYEAR.MONTH.<commit count>` version, and the developer badge. Upstream changes
are merged into the fork now and then without conflicts.

"Open Ring" is the app's name. It doesn't use Oura's name as its own, nor its logo, art or look, and says plainly that it is an independent project, not affiliated with Oura Health.
Screens: [`design/screens.html`](design/screens.html), PNGs in
[`design/renders/`](design/renders).

## 1. Constraints from upstream

| Fact (from the repo) | What it means for the app |
|---|---|
| Everything is Rust: `oura-protocol` (pure), `oura-link` (`Transport` + `OuraClient`), `oura-analysis`, `oura-store` (rusqlite). | The engine is Rust. A Go engine would need cgo or a rewrite, and a rewrite would end upstream merges. Go stays for tooling only, if anywhere. |
| `Transport` has two methods: `write(&[u8])` and `subscribe() -> broadcast::Receiver<Vec<u8>>`. | This is the seam. On desktop it is `btleplug`; on Android the shell owns the GATT connection and relays frames. No upstream code changes. |
| `btleplug` on Android needs JNI and a Java support library. | Don't use it there. Android's `BluetoothGatt` in Kotlin is the reliable path, and also handles bonding, Companion Device association and background rules. |
| Scores (readiness, sleep, activity) are only partly ported. Oura's own SleepNet model can't ship. Gen3 rings report stages themselves (`sleep_phase_data`); upstream's stager (`sleepstaging`) estimates them from beats, motion and temperature with its own MIT-licensed model. | The UI is metric-first. Each metric is driven by what the engine says it can compute. Stages are the ring's when it sends them, else the stager's estimate, labelled as one and staged once in the background (`staging`). Sleep and readiness scores use upstream's recovered weights over Open Ring's own contributor curves (upstream's are fitted per person from an Oura export) and say so; activity stays unscored (its goal lives in Oura's account). Proprietary models are never bundled. |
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
│ openring-engine (Rust, jniLibs/<abi>/libopenring_engine.so)       │
│  RelayTransport: impl oura_link::Transport over the relay       │
│  OuraClient → oura-store (SQLite in files/engine) → analysis    │
│  HTTP: /api/* (the web client)   /_engine/* (shell only)        │
│  serves the embedded web bundle                                 │
└─────────────────────────────────────────────────────────────────┘
```

Same desktop binary, `openring serve`: it uses `BtleplugTransport` and the same
web client, so a Linux box by the bed can sync the ring and serve the dashboard.
That is server mode (phase 4), CountRoster's "Connect to a server": the
app's first screen takes the server's address and token and shows its pages.

### Launcher contract (as in CountRoster's `cmd/engine`)

- Flags: `--data <dir> --port 0 --tz <IANA>`. `OPENRING_ENGINE_SECRET` is in the
  environment.
- The engine prints one `OPENRING_ENGINE_READY {"port":…,"api":N}` line and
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
- `GET /api/nights` → `{nights, naps, days, undated_nights, available}`;
  `GET /api/nights/:id` (what this section first called capabilities is
  `available`; trends are computed by the web client from the nights list).
  A short bedtime in the daytime is a nap (`engine/src/naps.rs`): `naps` has
  the nights' shape but is never among them, `days` is each local day's
  night, naps and total, and `/api/nights/:id` serves a nap by its id too
- `GET`/`PUT`/`DELETE /api/homeapi`, `POST /api/homeapi/push` (§10)
- `GET /api/ring`, `POST /api/ring/sync`, `PATCH /api/ring/features`
- `GET /api/live/hr` (server-sent events; closing the stream sends the ring OFF)
- `POST /api/data/export`, `POST /api/data/import`, `POST /api/data/redecode`
- `/_engine/link`, `/_engine/pair`, `/_engine/key` (import/export; never
  through `/api`)

All of this is in a new `openring-engine` crate, as small components with narrow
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
├─ README.md CLAUDE.md   upstream; ours lives in openring/
├─ .github/workflows/    ours only (upstream has no .github)
│    openring-ci.yml  openring-release.yml  upstream-sync.yml  dco.yml
└─ openring/
   ├─ Cargo.toml         its own workspace; path deps on ../crates/*
   ├─ engine/            openring-engine (lib) + bins: engine, openring
   ├─ web/               Vite + React client (CountRoster's stack and tokens)
   ├─ android/           :core (plain Kotlin rules, JVM-tested) + :app (glue)
   ├─ art/               icon.png, banner.png (the master artwork) + derived
   ├─ icons/             Go: derives every icon and hero image from art/
   ├─ scripts/           version.mjs, build-android.sh, licenses.mjs
   ├─ CHANGELOG.md  DESIGN.md  CLAUDE.md  LICENSING.md  CLA.md
```

Because `openring/` has its own Cargo workspace, a merge never conflicts on the
root `Cargo.toml` or `Cargo.lock`. If an upstream change to a crate's API breaks
the engine, CI on the sync PR shows it.

## 4. Pulling from upstream

- Remote `upstream` = `https://github.com/Th0rgal/open_oura`. `main` is ours.
- **Merge, never rebase.** Rebasing would rewrite commit counts that releases
  already shipped. A merge only adds commits, so the version keeps rising.
- `upstream-sync.yml` runs weekly (and on demand). It fetches upstream; if there
  is anything new, it merges into the `upstream-sync` branch (a merge commit,
  signed off) and opens a PR, or updates the one already open. The PR body
  lists the new upstream commits. A merge that conflicts opens nothing: the run
  fails and its summary lists the files to resolve by hand. PRs opened with the
  default token don't trigger CI; a `UPSTREAM_SYNC_TOKEN` secret fixes that.
- CI on that PR runs upstream's `cargo test`, the engine suites, the web tests
  and the Android JVM tests. A decoder change also runs `redecode` against the
  fixture DB and diffs the nightly output.
- The fork keeps no patches to upstream files. A fix we need goes upstream as a
  PR from a topic branch. If we can't wait, it goes in `openring/` (a wrapper or
  a local decoder), not in `crates/`.
- **DCO:** `dco.yml` checks only commits that aren't reachable from
  `upstream/main`. Upstream commits aren't ours to sign off, and the sync PR
  would always fail otherwise. Every commit of ours is `git commit -s`.
- The engine reports the upstream commit it was built from
  (`git merge-base HEAD upstream/main`, stamped at build). Settings → About shows it.

## 5. Versioning (as in CountRoster)

`vYEAR.MONTH.<commit count>`. YEAR.MONTH comes from HEAD's committer date in UTC;
the patch is `git rev-list --count HEAD`, upstream commits included (213 at
the start of phase 1, so the first builds are `v2026.12.2xx`). `openring/scripts/version.mjs` is the only
place the version is worked out:

- `--cargo-env` sets `OPENRING_VERSION` for the engine's `env!`.
- Vite's `define` puts it into the web bundle.
- Gradle reads `--all` for `versionName`/`versionCode`, as `sand-version.gradle.kts` does.

A shallow clone reports patch 0. Release checkouts use `fetch-depth: 0`. A push
to `main` whose version has a `## vX` heading in `openring/CHANGELOG.md` releases:
the signed APK (`OPENRING_ANDROID_*` or the shared `ANDROID_KEYSTORE_*` secrets)
plus `openring-linux-arm64`.

## 6. Brand and developer badge

- The artwork is the owner's: `art/icon.png` (the ring, square) and
  `art/banner.png` (the ring between two heartbeats). `icons/` (Go, standard
  library only, after SandHarbor's `sand-icons`) derives the adaptive launcher
  icon, the first screen's hero, the README banner and the store icon from
  them; its test fails on drift. The app's palette is taken from the artwork:
  backdrop `#011F23`, emerald `#209D7A`. The app is dark only.
- The developer badge is CountRoster's `dev_badge.png` / `dev_badge_full.png`. It
  sits in the web client's header, on the first screen and in About. A tap shows
  the three-second full-screen flash. `DevFlash` (`:core`) is copied verbatim
  with its test against `openring/web/src/styles.css`. If it changes a third
  time, it moves to a small shared module.

## 7. Android specifics

- **Pairing.** `CompanionDeviceManager.associate` with a name filter. This gives
  background BLE and no location permission on Android 12+. `RingGatt` bonds
  an unbonded ring before connecting (upstream's Windows path needs an
  encrypted link), raises the MTU, enables notifications on the CCCD and
  writes with response. Then pair (new key, `POST /_engine/pair`), or import a
  key file.
- **Key at rest.** Sealed (`ring.key.sealed`, AES-256-GCM, 0600) with a seal
  the shell keeps wrapped by an Android Keystore key and passes the engine in
  `OPENRING_ENGINE_SEAL`. An install from before is sealed in place by the
  upgrade; a seal that is lost (the Keystore cleared) reads as "no key", and
  the first screen asks for it again. Without a usable Keystore the key stays
  a private file, as before.
- **Export.** `POST /api/data/export` writes a consistent copy of the
  database (`openring-YYYY-MM-DD.sqlite`, one kept). In the app it is saved
  where the owner picks (Android's "save to" screen: the phone, a card, a
  cloud folder) or handed to the share sheet through a FileProvider limited
  to that folder; a browser downloads it.
- **The first screen is one thing at a time.** A welcome page offers three
  ways in: set a ring up, restore from a backup, use a server. Each leads
  to pages with a single task and a way back: find the ring, then pair it
  (or import its key), with the reset a page off the pairing step;
  restoring (the data from an export, the ring from HomeAPI); the server.
  Which page shows and where back leads is `SetupFlow` (`:core`, pure,
  tested): the way walked so far, a page never on it twice, kept across a
  rotation. With a ring and its key the welcome page becomes the way into
  the app. "Use a server" from Settings opens on the server's page alone.
- **A ring that won't pair.** A ring set up before keeps its key until it
  is reset to factory settings; an install that lost the key (the app was
  removed, the key not copied to HomeAPI) can only pair after that. The
  first screen's reset page tells the ring to reset over Bluetooth
  (`POST /_engine/factory-reset`, the shell's, after its dialog), with the
  key when there is one. Without it the command is still sent and the
  answer says so (`authenticated: false`): upstream's notes are that a ring
  only listens to an authenticated device, so the screen also gives the
  charger procedure that needs neither (upstream's `docs/factory-reset.md`,
  path B). Pairing then restarts the sync cursor, since that reset restarts
  the ring's clock.
- **Restore from an export.** Android keeps an app's data only as long as
  the app: removing it, or installing a build signed with another key,
  starts from nothing. `POST /api/data/import` takes an export as the
  request's body and adds its records to the database (`import`): nothing
  is removed, a second run changes nothing, and the ring's setup and key
  are not part of it (HomeAPI's restore, or the first screen, brings those).
  The export's events keep their capture times, so the ring's clock dates
  them as before; this install's own sync cursor is kept, and a ring it has
  never synced starts from the beginning on its next sync. Two ways in:
  Settings (the page uploads the file) and the first screen (the shell
  sends it with its bearer), where someone coming back to an empty app
  looks first; it needs no ring set up.
- **Beside Oura's app.** For someone using both for a while: Oura's account
  data export (a zip of CSV files) is uploaded in Settings, as often as
  they like (`POST /api/data/oura`, `oura`). It is kept in its own file,
  `oura_export.json`, never in the database: the ring's records stay the
  source, and forgetting Oura's data is one file removed. A sleep period
  the ring's records also have gives that night Oura's numbers to compare
  (its scores, durations, heart rate, HRV); one they lack becomes a night
  of its own, marked as Oura's, with Oura's hypnogram and series, so
  baselines and trends have no holes. Every night's scores are Open
  Ring's, so they compare night to night; Oura's own are shown as Oura's.
  The same export twice changes nothing, and a later one replaces the
  nights Oura analysed again. Activity, stress and workouts are not read
  yet.
- **Background sync.** A `SyncWorker` runs every 3 hours while the battery
  isn't low, and hourly while charging (`SyncSchedule`). It starts a short foreground
  service (type `connectedDevice`) while draining. The drain resumes at the store cursor, so a sync that gets killed
  loses nothing.
- **Time.** The engine takes `--tz` and embeds tzdata. The shell restarts it on
  a timezone change, as CountRoster does. The ring clock is aligned
  (`sync_time`) on every sync.
- **Live HR.** Server-sent events. When the stream closes, the screen leaves or
  the app goes to the background, the engine sends the OFF. Teardown is part of
  the operation, as upstream says.

## 8. Licensing

The repository is AGPL-3.0-only (root `LICENSE`). Upstream's code is MIT; MIT
lets it be combined into, and distributed as part of, an AGPL work, as long as
its notice travels with it: that is the root `NOTICE`, and upstream's code
stays available under MIT. `openring/` follows CountRoster (AGPL with a CLA,
permissive dependencies only): `LICENSING.md`, `CLA.md`, and `licenses/`
(Go), which checks every shipped crate, npm package and Gradle dependency and
writes the notices the Settings page links. No proprietary model or decompiled material is
ever committed (upstream's `.gitignore` already covers it).

## 9. Phases

1. **Engine skeleton** (done): `RelayTransport` and the sync and store wiring.
   Health, ring and sync API. `openring serve` with btleplug on Linux for
   testing. See `engine/` and `CLAUDE.md`. The relay runs over a WebSocket
   at `/_engine/link`, as designed. Two things were moved to later phases:
   wrapping the key with an Android Keystore key (phase 2; until then it is a
   0600 file in the app's private storage) and the `upstream-sync` workflow
   (phase 3; `dco.yml` already skips upstream's commits, and `openring-ci.yml`
   runs upstream's suite as well as ours).
2. **Android shell** (done): `:core` (relay wire + state machine, launcher
   contract, engine client, `SyncRunner`; its tests drive the real engine
   through a fake GATT), `:app` (`RingGatt`, CDM pairing, `SyncWorker`,
   version, badge, icon), `scripts/build-android.sh` (the engine for bionic
   with the NDK). Screens: first screen and a native Ring screen; Settings
   moves to the web client in phase 3. Not yet on a real ring. Moved on: the
   Keystore wrap and sync-on-charge.
3. **Night, Trends and Live** (done): the web client (`web/`, Vite + React)
   embedded in the engine and shown in a WebView locked to the engine's
   origin. Nights are built from oura-store's events (`clock`, `nights`,
   `analysis`); "capabilities" became an `available` block on the nights
   response, saying which series and stages this build and ring give. Live
   heart rate over SSE, one shared stream torn down when nobody watches.
   HomeAPI: a periodic, change-only copy of nights and ring facts to the
   owner's HomeAPI server, and restoring the ring from it on a new install.
   The release workflow (`openring-release.yml`). Not yet on a real ring.
4. **Your data and server mode** (done): export of the database, re-decoding
   stored events after a decoder upgrade, the key sealed with a Keystore key,
   sync on the charger, the event log. Server mode: `openring serve` keeps
   its token (`openring token`), the first screen can "Use a server", and the
   app then shows the server's pages, origin-locked, with nothing running on
   the phone (`AppMode`, `ModeStore`); Settings and the error screen switch
   back. Switching moves no data. The licence check (`licenses/`, Go) and
   the third-party notices; the CLA. Tried on a Ring 4.
5. **Activity and the ring's settings** (done): the Activity tab from the
   ring's MET levels and its own workout detection (`activity`), the
   measurements switches and Ring → Advanced (`ringops`), °C/°F. Workout
   names are estimates: Oura names workouts with a cloud model. Steps are
   estimates too (`steps`): nothing decodes the ring's step count, so each
   hour averages the estimates it has: the ring's motion records (gait
   cadences after sbilling/cracked-oura), its MET levels (rates after
   Th0rgal/open_health) and, when shared, the phone's count from Health
   Connect (`HealthSteps`, `PUT /_engine/phone-steps`). Health Connect's
   other data joins the ring's (`health`, `PUT /_engine/health`): its
   workouts name the ring's or are added with the ring's numbers, a
   measured weight counts calories and has a trend, measured distance beats
   steps × 0.762, and a watch's calories sit beside the ring's.
6. Scores, as upstream ports them: upstream computes them only in its Python
   tools, against a personal calibration, so the Night page says so for now.

## 10. HomeAPI

If the owner configures a [HomeAPI](https://github.com/chinmay28/homeapi)
server (Settings), the engine copies its data there: after every sync and on
an interval (15 min to a day, default an hour).

- Entries, all in one category (default `openring`): `openring-night-<id>` for
  the last 90 days of nights, `openring-nap-<id>` for their daytime naps (the
  same shape, `kind: "nap"`), `openring-latest` (ring facts and the last
  night) and `openring-ring` (address and name, and the key only if the owner
  ticks "back up the key": HomeAPI has no auth, so that is opt-in).
- Change-only: the engine keeps a digest of each entry it wrote and skips the
  unchanged ones; a new destination writes everything again. A failed write
  stops the push and the next one resumes.
- A URL may carry `user:password@` (for a server behind a proxy with basic
  auth); the password is never served back.
- **Restore**: on a fresh install the first screen can read `openring-ring`
  and set the ring up from it (`POST /_engine/restore`, shell only). The data
  itself comes back from the ring on the next sync; HomeAPI holds summaries,
  not raw events.
