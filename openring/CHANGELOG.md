# Changelog

A `## vYEAR.MONTH.N` heading here, for the version a commit on `main` builds,
is what will release it (as in CountRoster). Nothing is released yet.

## Unreleased

- Server mode: `openring serve` keeps its token (`openring token`), and the
  app's first screen can use a server instead of a ring: the phone shows the
  server's pages and runs nothing. Settings switches between the two in one
  tap; switching moves no data, and an existing install stays on the phone.
- Your data: export the database (Settings; the share sheet in the app, a
  download in a browser or from a server), API level 4.
- The ring's key is sealed with an Android Keystore key; an install from
  before is sealed in place by the update.
- Background sync also runs hourly while the phone charges.
- A newer build re-decodes what is stored when upstream's decoders improve.
- Licences: `LICENSING.md`, a CLA, the dependency licence check
  (`licenses/`, Go) and the third-party notices, linked from Settings.

- Live heart rate: one continuous stream. It used to restart every 10 s,
  each time setting the ring's sensor back to automatic before a real one
  could find a pulse, so the page waited for beats forever (seen on a Ring 4).
- Events: the Ring page's event count opens a list of the ring's events,
  counts by kind and the newest 100, each with its fields (`/api/events`,
  API level 3).
- The web client (`web/`): Night (hypnogram, heart rate, HRV, temperature,
  SpO2), Trends, Live heart rate, Ring and Settings, embedded in the engine
  and shown in the app's WebView. `openring serve` prints a login link for a
  desktop browser.
- The engine: nights from the ring's events, live heart rate over SSE, and
  the web client served from the binary (API level 2).
- HomeAPI: a change-only copy of nights and ring facts to a HomeAPI server,
  after each sync and on an interval; the first screen can restore the ring
  from it.
- `openring-release.yml`: the APK and the desktop engine, gated on this file.
- The repository is AGPL-3.0-only; upstream's MIT notice is in `NOTICE`.
- The Android shell: the BLE relay over Android's GATT, companion-device
  pairing, pairing a reset ring or importing its key, a ring screen with Sync
  now, background sync every 3 hours, the developer badge and the version.
- Named Open Ring, with the owner's artwork: launcher icon, hero and banner
  derived by `icons/`.
- `upstream-sync`: a weekly PR merging upstream open_oura.

- The engine: the open_oura crates behind a local HTTP API, with the BLE relay
  the Android shell will use, a sync job into oura-store, and `openring serve`
  for the desktop.
