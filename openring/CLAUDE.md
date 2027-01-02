# Open Ring — working in `openring/`

Open Ring is an Android app (and a desktop server) built on the open_oura crates
in this fork. Everything of ours lives in `openring/` and `.github/workflows/`;
the rest of the repository is upstream's. Design: `DESIGN.md`.

## Rules that keep upstream merges clean

- **Never edit upstream's files**: `crates/`, `docs/`, `tools/`, the root
  `Cargo.toml`/`Cargo.lock`, `README.md`, `CLAUDE.md`, `.gitignore`.
  Two deliberate exceptions, both licensing: the root `LICENSE` is the AGPL
  (the repository as a whole), and the root `README.md`'s License section
  points at it and at `NOTICE`, which carries upstream's MIT notice. If an
  upstream merge conflicts there, keep ours. A fix
  upstream needs goes to upstream as a PR; if we can't wait, work around it in
  `openring/` (a wrapper, or our own SQL against oura-store's schema with a
  test that pins it, as `engine.rs`'s `latest_battery` does).
- **Merge upstream, never rebase onto it.** The version's patch number is the
  repository's commit count, upstream's commits included; a rebase would
  rewrite numbers that shipped. The remote is
  `upstream = https://github.com/Th0rgal/open_oura.git`.
- `openring/Cargo.toml` is a separate workspace with path dependencies on
  `../crates/*`, so a merge never conflicts on a workspace or lock file.

## Upgrades are never disruptive

Installing a new version over an old one must keep everything working:
the ring stays paired, its key and data stay, and nothing asks to be set up
again. Every change has to hold to that:

- **Same identity.** `applicationId` never changes, and releases are signed
  with the same key, or Android refuses the update (or the owner must
  uninstall, losing the data). `versionCode` is the commit count, so it only
  rises: never rebase or squash shipped history.
- **The data directory is kept as it is.** `openring.sqlite`, `ring.json`,
  `ring.key` and the `homeapi*.json` files are never deleted, moved or
  rewritten in a way an older file can't be read back. A new field in a
  file gets `#[serde(default)]`; a renamed or removed one is still accepted.
  The database's schema is oura-store's (migrations, append-only); our own
  SQL against it must work on every schema a shipped build wrote.
- **No new step for an existing install.** A feature that needs setup is
  off until the owner sets it up; a new requirement (a permission, a key
  format) is met for existing installs by the upgrade itself, not by sending
  them back to the first screen.
- **Background work survives.** `SyncWorker`'s unique work name and its
  `KEEP` policy stay, so an update neither drops nor doubles the schedule.
- **The engine and the shell may meet across versions only within one
  APK**, but the engine's data must be readable by the next engine, and a
  phone that was mid-sync when it updated just resumes from the cursor.
- Test it: a change to a stored file or to setup comes with a test that
  reads what the previous version wrote.

## Every commit is signed off

`git commit -s`, with the trailer matching the author exactly
(`.github/workflows/dco.yml` checks every commit of ours, skipping upstream's).
In a fresh clone: `git config format.signOff true`.

## Commands (run in `openring/`)

```bash
cargo test                       # engine: unit, API contract, end-to-end launcher; whoop-protocol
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

## The WHOOP protocol (`whoop-protocol/`)

A second workspace member: the WHOOP strap's BLE protocol (4.0 and 5.0 / MG)
as bytes, pure and with no dependencies; `whoop-protocol/README.md` has its
contract, how sure each part is, and its sources. Not yet used by the engine.
Hold to its three rules: a history chunk is stored before it is acknowledged
(`Chunk::stored` is the only way to an `Ack`), `command` stays an allow-list
with no bare-opcode builder, and a packet that isn't understood is kept whole.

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
| `data` | the data dir: `openring.sqlite`, `ring.json`, the ring's key (`ring.key.sealed` with a seal, else `ring.key`; 0600). A plain key from an earlier version is sealed in place |
| `seal` | AES-256-GCM with the shell's seal (`OPENRING_ENGINE_SEAL`), the file's name as AAD |
| `export` | `openring-YYYY-MM-DD.sqlite`: a consistent copy of the database, one kept, 0600 |
| `import` | an export brought back: `merge(upload, db)` adds its records and removes nothing (events, the phone's clock anchors, readings; a ring this install never synced gets its `device` row and no cursor, so its next sync asks for everything). An event both hold takes the export's capture time, so capture order is the one an install never reset would have. All or nothing, in batches (`temp_store = MEMORY`: no temp directory on Android); the same file twice changes nothing. Our SQL against oura-store's schema, pinned by its tests, an older schema included. Uploads wait in `imports/`, swept at start |
| `token` | `openring serve`'s token, kept in `server.token` (0600); `openring token` prints it |
| `gate` | the per-launch secret: cookie (the page, `/api`) or bearer (the shell, everything) |
| `api` | handlers only, no decisions |
| `launcher` | flags, `OPENRING_ENGINE_SECRET`, the `OPENRING_ENGINE_READY {…}` line, exit on stdin EOF |
| `clock` | the ring's clock: ring-time deciseconds to unix time, from upstream's `epoch_time.py`; rows in capture order |
| `nights` | `Timeline::build_with(rows, &StageCache, utc_offset)`: nights (summary, stages, series), daytime naps in a list of their own (`naps`: the same shape, never among the nights, their baselines earlier naps'), sleep by the day (`days`), undated nights, what is available, and the nights and naps still to stage. Stages are the ring's hypnogram when it sent one, else the cache's estimate; wakings count from `WAKE_MIN_S` (2 min). Blood oxygen from the ring's percentages (`0x6f`) or, when it has more of them, its ratios (`0x8b`) |
| `oura` | Oura's own numbers beside the ring's, from the account's data export (a zip of CSV files whose columns are its API's fields). `read(path)`: the zip or one CSV file; a file is known by its columns, never its name (`oura::csv`: `;` or `,`, quoted cells, JSON cells); sleep periods (`bedtime_start`…: durations, the 5-minute hypnogram, heart rate, HRV) and by the day the sleep score, readiness score and temperature deviation, blood oxygen; the rest is passed over. `OuraData` (`oura_export.json`): `merge` replaces a kept sleep the export's overlaps and a day's numbers, so the same export twice changes nothing; nothing is removed but by `DELETE /api/data/oura`. `join(nights, naps, data, utc_offset)`, before baselines and scores: a sleep sharing half the shorter's time with a ring night gives it its `oura` reference (the night stays the ring's); any other becomes a night or nap with `source` `oura`, stages `oura`, scored by Open Ring's own scores. Served without a database too. Pure but for `read` |
| `naps` | which bedtimes are naps, and sleep by the day. `kind(start, end, utc_offset)`: a nap is under 3 hours in bed *and* in the daytime (its midpoint from 09:00 to 21:00 local); a long sleep in the day or a short one at night is a night. `days(nights, naps, utc_offset)`: for each local day with any sleep, the night that ended on it, its naps and their total (asleep where staged, else in bed). Pure |
| `spo2` | a night's blood oxygen: `percent(r)` converts a ratio with upstream's `spo2_simple` and the gen-4 coefficients (85–100 %); `summarize` gives the average, lowest (of 5 minutes), share under 90 % and breathing dips (≥ 3 points under the prior 10 minutes' median, counted once until it recovers) per hour, labelled few/some/frequent. An estimate, never a diagnosis |
| `staging` | sleep stages estimated by upstream's stager (`sleepstaging::events::collect` + `pipeline::stage_night_default`, its bundled MIT model) from a night's beats, motion and temperature. `night_key` names a night's inputs (a digest of the events the stager reads, the profile, the model); `StageCache` (`sleep_stages.json`, derived, safe to delete) keeps each key's result, failures included; `stage_pending` stages newest first, saving after each night |
| `scores` | sleep and readiness scores, 0–100: upstream's recovered contributor weights (`docs/algorithms/score-weights.md`) over Open Ring's own curves (`scores::curves`; upstream fits its curves per person from an Oura export and ships none). `apply(nights, activity, utc_offset)`: pure; a missing contributor is dropped and the rest reweighted (`provisional`), under half the weight is no score; a bedtime under 3 hours isn't scored, and naps are never passed in |
| `profile` | the ring's newest profile (`0x5c`: age, weight, height, sex; unset fields `None`), for the stager's scalars and VO2 max |
| `vo2max` | VO2 max: the heart-rate ratio estimate (`15.3 × HRmax / HRrest`, HRmax `208 − 0.7 × age`; resting HR the median nightly lowest of 14 days, ≥ 3 nights; age the ring profile's), a level against ACSM medians for age and sex, and Health Connect's measurement, which is the current value when under 180 days old. Pure: `compute(nights, profile, measured, now)` |
| `stress` | daytime stress and recovery, Open Ring's own (Oura's are models we don't ship): `readings` dates the beat-interval events (`0x60`); `compute` keeps the awake (outside every night and nap) and sedentary (MET ≤ 1.8 in the bin and the one before) ones, in 15-minute slots of heart rate and RMSSD; each day against the median and spread of the 14 days up to it (≥ 24 slots): z ≥ 1 stressed, 0–1 engaged, −1–0 relaxed, ≤ −1 restored; days summed up (stressful/normal/restored); resilience from 14 days of sleep recovery (`sleep_recovery`: sleep score, HRV balance, overnight recovery) and daytime recovery (restored against stressed), ≥ 7 nights. Pure; `analysis` composes it |
| `localtime` | the local UTC offset at a time (`localtime_r`, which honours the launcher's `TZ`): the sleep score's timing |
| `events` | `EventLog::build(rows, keep)`: counts by kind and the newest events, dated; the phone's clock anchors left out |
| `activity` | `Activity::build(rows)`: the ring's MET levels (`0x50`) in quarter hours (intensity, MET-minutes, calories by the ring profile's weight) and workouts: the ring's own (`feature_session` for exercise HR) and sustained effort. What a workout *looks like* is an estimate, said as one; the ring's own step events wait for an upstream decoder (they are counted) |
| `health` | what Health Connect adds beyond steps: workouts, weights, distance, active calories and VO2 max (`HealthData`, `health_connect.json`), sent by the shell as `HealthUpdate`s to `PUT /_engine/health`: each replaces its span, kind by kind (a kind left out is kept). `Activity::serve` joins it with the ring's: a workout names the ring's at the same time (half the shorter overlapping) or is added with the ring's numbers; the newest weight (ring profile or measured) counts calories; measured distance beats steps × 0.762 |
| `steps` | steps by the hour, an estimate: the mean of the ring's motion records (`0x47`), its MET levels and the phone's count (`PhoneSteps`, `phone_steps.json`, sent by the shell to `PUT /_engine/phone-steps`), each where it has the hour |
| `analysis` | the timeline (scored, Oura's export joined in), the event log, activity and stress, cached until oura-store's tables change, the stage cache gains a night or Oura's export changes (`oura_changed`); `stage_pending` runs the staging, one at a time, started by `Engine::nights` and after a sync (about a second a night, so never inside a request) |
| `ringops` | what may be changed on the ring: upstream's capture features (on/off, read back; `features.json` caches the last read) and a factory reset confirmed by the serial typed back. The first screen's reset (`Engine::reset_ring`, `/_engine/factory-reset`) is the shell's, confirmed by its dialog: it authenticates when a key is on file and says so (`authenticated`), and sends the reset as it is when the key was lost, which a ring may ignore. Pairing (`Engine::pair`) restarts the ring's sync cursor: a reset can restart the ring's clock, and the old cursor would then sit past everything it can report |
| `live` | `LiveHub`: one live heart-rate stream shared by every listener; stops when none is left, at the cap, or for a sync. One run of upstream's `live_heart_rate`, stopped from outside: never in short pieces, which reset the sensor before it finds a pulse |
| `web` | the embedded `web/dist`, SPA fallback; unknown `/api`/`/_` paths stay JSON 404s |
| `homeapi` | the copy to HomeAPI: config, entries, change-only `push`, `restore`; `Remote` is the HTTP seam |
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
  left open costs the ring's battery. Closing a relay connection waits for
  the shell to report the link down, or an immediate reconnect would find
  the old link "connected" and lose it (`link::tests`).
- **Anything that talks to the ring takes `ring_busy`** (`Engine::connect`):
  a sync, a live stream, pairing, measurements, a reset, a re-decode.
- **Don't assert the stamped version string in a test.** An unstamped build
  says `v0.0.0`/`unknown`; a shallow clone makes `version.mjs` report patch 0.
- **HomeAPI has no auth.** The key goes there only when the owner opts in
  (`backup_key`); a URL's password is never served back (`redacted()`).
  Pushes are change-only by digest, and the entry keys and shapes are a
  contract with restore (`tests/homeapi.rs`).
- Never commit Oura's models, decompiled material, captures, databases or
  keys (upstream's `.gitignore` covers its paths; keep it that way here).

## The web client (`web/`)

Vite + React + TypeScript (strict), vitest with jsdom. `api.ts` is the only
place that knows the engine's shapes (mirrors `tests/api.rs`; `API_LEVEL`
with `version::API_LEVEL`); pages take an `Api`, and tests use `FakeApi`.
No domain logic here beyond presentation (trends are means over nights,
nap trends sums and means over the engine's `days`).

```bash
cd web && npm ci && npx tsc --noEmit && npm test && npm run build
```

`build-android.sh` builds it before the engines, which embed `web/dist`.

## The Android shell (`android/`)

`:core` is plain Kotlin and holds every decision; `:app` is Android glue.

| Piece | Contract |
|---|---|
| `RelayWire` | the Kotlin half of `relay::wire`; `RelayWireTest` pins the same bytes as the Rust tests |
| `RelayClient` | the shell's relay state machine: hello first, one write in flight, every write answered, link changes reported. Not thread-safe: one thread |
| `RelayLink` | keeps one WebSocket to the current engine's `/_engine/link`, with backoff; everything on its single-threaded executor (`post {}` for GATT callbacks) |
| `EngineCommand`, `Ready`, `EngineProcess` | the launcher contract with `launcher.rs`; change both together |
| `EngineClient`, `SyncRunner` | the shell's bearer calls; one sync start to end. `importData` sends an export as it is read (chunked), for the first screen's restore |
| `SetupFlow` | the first screen's pages (`Welcome`, `Find`, `Key`, `Reset`, `Restore`, `Server`) and the way between them: the pages walked so far, a page never on it twice (`open` goes back to one already there), `back`, `home`, and `save`/`restore` for a rotation. `SetupActivity` shows `page` and decides nothing; a new page gets its place here and a test |
| `Pages` | which URLs the WebView keeps (the engine's origin) and which open in the browser |
| `RingGatt` (`:app`) | `RelayClient.Gatt` over `BluetoothGatt`: bond, LE connect, MTU, CCCD, write with response; every callback posted to the relay thread, stale ones dropped by generation |
| `EngineHost` (`:app`) | one engine and one relay for the process; restarts on a timezone change, stops on a server |
| `Origin`, `ServerCheck`, `AppMode` | server mode: an address (bare host means port 8788), whether a token gets in (`/_login` 303 or 401), where the app runs and what "switch" does |
| `ModeStore` (`:app`) | the mode, the server's address and token, in the app's preferences; none means the phone |
| `Seal`, `KeystoreSeal` (`:app`) | the ring key's seal, wrapped by an Android Keystore key |
| `SyncSchedule` | the background plans: every 3 h, hourly on the charger (unique names, `KEEP`) |
| `BatteryAlerts`, `BatteryNotifier` (`:app`) | low-battery notices: once each at 20, 10 and 5 % as the ring's battery falls (a jump alerts once, for the lowest), re-armed by charging; fed after every sync |
| `PhoneSteps`, `HealthBody`, `HealthSteps` (`:app`) | Health Connect, when the owner turns it on in Settings (off by default): steps, workouts, weight, distance, active calories, VO2 max, each read only if allowed, from where its own last read ended (records go back a week again: watches sync late), to `/_engine/phone-steps` and `/_engine/health`. Exercise types map to the engine's slugs (`HealthBody.EXERCISE_TYPES`, Health Connect's constants). Read when the app opens and after a background sync; off forgets it all. An install that shared only steps keeps doing so: the rest is offered in Settings, never asked on update |
| `Exports` | which files may leave, by the share sheet or saved where the owner picks (`engine/exports/`, the export's name only), and the type the "save to" screen is told so the name stays `….sqlite` |

Things to preserve:

- **No domain logic in Kotlin.** Protocol, sync and storage are the engine's.
  Restoring from an export is the engine's merge (`POST /api/data/import`):
  the page uploads the file from Settings, for which the shell only opens
  Android's file picker (`MainActivity.Chrome`), and the first screen
  sends it itself (`EngineClient.importData`), before any ring is set up.
  Saving an export is the shell's "save to" screen (`saveExport`).
- **Server mode moves no data.** Switching flips `ModeStore` and nothing
  else; the phone's engine data stays in `files/engine`. On a server the
  WebView is locked to the server's origin, the bridge answers only its
  pages, and `SyncWorker` and the timezone restart do nothing. The native
  "Use this phone instead" on the error screen is the way back from a server
  that can't be reached: keep it.
- **The engine is built for bionic** (`*-linux-android`, NDK clang), not musl:
  bionic's syscalls are the ones Android's seccomp filter allows, and its
  `localtime` honours `TZ`.
- `RealEngineTest` and the engine's `fake::gen3_ring` are the same script;
  change both together.
- Images under `android/app/src/main/res/{mipmap-*,drawable-nodpi/hero.jpg}`
  and `art/readme-banner.jpg`, `art/store-icon-512.png` are generated: edit
  `art/icon.png`/`art/banner.png` or `icons/outputs.go`, never the outputs.

## Workflows

- `openring-release.yml`: on a `## <version>` section in `CHANGELOG.md`
  (or a `v*` tag / `release/v*` branch), the APK and `openring-linux-*`.
  Asset names are a contract with the README.
- `openring-ci.yml`: upstream's suite, the engine, the web client, the icons,
  the dependency licences, and Android
  (`build-android.sh` with `:core:test`, `:app:testDebugUnitTest`, lint).
- `upstream-sync.yml`: weekly merge of upstream `main` into `upstream-sync`
  and a PR. Merge that PR with a merge commit, never squash or rebase.
- `dco.yml`: sign-off on our commits, upstream's skipped.
- `cla.yml`: the CLA, once per outside contributor (see Licensing).

## Licensing

`LICENSING.md` and `CLA.md` say why: the maintainer may also ship builds
under other terms, which only works for code the project owns and permissive
dependencies. `licenses/` (Go, standard library) checks every shipped crate
(`cargo metadata` for each target in `Targets`), npm package and Gradle
dependency (`GradleGroups`: a new group fails until it is listed), and
writes `web/public/third-party-notices.txt` (the web build's `prebuild`,
gitignored). CI: "Dependency licences". `cla.yml` skips the maintainer's PRs
and `upstream-sync`.

```bash
cd licenses && go test ./... && go run . check
```

Upstream's crates are MIT. `openring/` is AGPL-3.0-only (`LICENSE`), as
CountRoster is; shipped dependencies must be permissive (MIT/BSD/Apache/ISC).
The repository as a whole is AGPL-3.0-only (root `LICENSE`, the same text
as `openring/LICENSE`). Upstream's MIT notice is in the root `NOTICE`: MIT
requires it to travel with upstream's code, which stays available under MIT.
