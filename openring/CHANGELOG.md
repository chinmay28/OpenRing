# Changelog

A `## vYEAR.MONTH.N` heading here, for the version a commit on `main` builds,
is what will release it (as in CountRoster). New work goes under
`## Unreleased` until a release names its version.

## Unreleased

- Use Oura's app and Open Ring side by side. Settings → "From the Oura
  app" takes Oura's account data export (the zip, as it is) as often as
  you like. A night Open Ring missed is filled in from it, with Oura's
  sleep stages, heart rate and HRV, so trends and baselines have no holes;
  a night both have stays Open Ring's and shows Oura's numbers beside it
  ("Compared with Oura"), scores included. A newer export only adds what
  is new, the ring's own records are never changed, and "Forget Oura's
  data" takes it all away again. Oura's activity, stress and workouts are
  not read yet.

- A night without blood oxygen says why. The card was simply missing, with
  nothing to say the ring measures it only when "Blood oxygen (SpO2)" is
  on. Now the night says whether it is switched off on the ring (as last
  read) and links to Ring, where it is switched on.

## v2026.12.251

- A simpler first screen. It was one long page of six cards; now it opens
  on a welcome page with three ways in ("Set up my ring", "Restore from a
  backup", "Use a server instead") and each leads to pages with one thing
  to do and a way back. Setting a ring up is two steps, find it and pair
  it, and a ring found before goes straight to the second. Restoring (your
  data from an export, the ring from HomeAPI) and the server each have a
  page of their own. Once the ring has its key the welcome page says so
  and opens the app. Nothing it could do before is gone.

- Reset the ring from the first screen. A ring that was set up before keeps
  its key until it is reset to factory settings, and pairing had no way to
  get it there: the reset was under Ring → Advanced, inside the app. "It
  won't pair", under the pairing step, opens a page that tells the ring to
  reset over Bluetooth (it asks first). With the ring's key on the phone
  that is certain. Without it (the app was removed and the key wasn't
  copied to HomeAPI) the command is still sent, but a ring usually listens
  only to a device that knows its key, so the page also gives the steps to
  reset it on its charger, which needs no key and no phone. API level 14.

- Pairing a reset ring starts its next sync from the beginning. A reset on
  the charger restarts the ring's clock, and the place the last sync
  reached would have been ahead of everything the ring reports from then
  on: no sync would have brought anything.

## v2026.12.250

- The same app as v2026.12.249, whose release was published without its
  APK: Maven Central refused the build's downloads (429, too many requests)
  three times over. The Android build now asks Google's mirror of Maven
  Central first, and the build script waits and tries again on that answer.

## v2026.12.249

- Restore your data from the first screen. A new card there, "Coming back ·
  Restore your data", takes an exported database and brings its nights and
  everything else back before the ring is set up: after a reset or a
  reinstall that screen is where you land, and the restore was only in
  Settings, behind the ring's setup. The ring's key is not in an export, so
  the ring is still set up as before (found and paired, its key file
  imported, or restored from HomeAPI); in either order.

## v2026.12.248

- Restore from an export. Settings → Your data → "Restore from an export"
  takes a database you exported earlier (`openring-YYYY-MM-DD.sqlite`) and
  adds its records to the app's: the nights, naps and everything else in it
  come back, dated as they were. Nothing already there is removed, picking
  the same file twice changes nothing, and what the app has synced since is
  kept after it. The ring's setup and key are not in an export: set the ring
  up first (or restore it from HomeAPI), then restore the data. For a phone
  that was reset or replaced, or an app that had to be removed and installed
  again. API level 13.

- An export can be saved on the phone. "Export the database" now opens
  Android's "save to" screen, to put the copy in Downloads, on a card or in a
  cloud folder; "Share a copy" is the share sheet, as before. Until now the
  share sheet was the only way out, and on a phone whose file app isn't in
  it the copy could only be sent to someone.

- The ring's battery is the newest reading by its time, not by the order it
  was stored in (a restore adds older readings).

## v2026.12.247

- Daytime naps are told apart from your nights. A nap is a sleep of under
  three hours in the daytime (its midpoint between 09:00 and 21:00); a long
  sleep in the day (a night shift's) or a short one in the small hours is
  still a night. "Last night" is now always a night, never the doze after
  it: a night's page lists the naps of its day, and each nap opens on a
  page of its own (stages, heart rate, HRV, temperature; no scores), with
  arrows from nap to nap. Trends has the naps' own numbers for the range
  (how many and on how many days, how long a nap lasts, when it usually
  starts, nap time by day) and "Sleep in a day", the night and its naps
  together. The nights' averages and "your usual" (lowest heart rate, HRV,
  temperature, sleep) no longer count naps, nor does VO2 max's resting
  heart rate; a nap's usual is your earlier naps. Nothing to set up: the
  naps already synced are sorted the same way. HomeAPI gets naps as
  `openring-nap-<id>` (earlier copies written as nights stay there).
  API level 12.

- The release workflow attaches its downloads to this repository's release:
  GitHub's CLI looked for it in upstream's (this repository is a fork), so
  v2026.12.243 was published without them.

## v2026.12.243

The first release of Open Ring.

- A cleaner Night page: the score comes first, and each number appears
  once. Opened, a score rates each part (Optimal, Good…) and gives a value
  only where the page doesn't already show it. The stage chart is labelled,
  with the hours beneath it; deep, light and REM are shares of the time
  asleep, and awake is a time. The stage details are one compact list
  inside the stages card, and time in bed sits in the header. "Woke up"
  counts wakings of two minutes or more, not every 30-second blip in an
  estimated night; restfulness in the sleep score counts the same way.

- Stress and recovery (a new Stress tab): each day's quarter hours read as
  stressed, engaged, relaxed or restored from your daytime heart rate and
  HRV, while awake and sitting still, against what is usual for you over
  two weeks, with the day summed up (stressful, normal or restored) and
  the last two weeks charted. Resilience (limited to exceptional) weighs
  two weeks of sleep recovery against daytime recovery. Open Ring's own:
  Oura's stress models aren't available to it. Needs the ring's daytime
  heart rate (Ring → Measurements). API level 11.

- Blood oxygen for every night, on the Night page and Trends: the
  average, the lowest, the share of readings under 90 % and breathing
  dips (falls of 3 points or more) per hour, with a 5-minute chart. Rings
  that send only their red/infrared light ratios (Ring 4) are converted
  with upstream's calibration and said to be an estimate; it is not a
  medical test. API level 10.

- VO2 max on Trends: estimated from your resting heart rate and the age in
  the ring's profile (the heart-rate ratio method), with how it compares
  for your age; a watch's measurement from Health Connect, when there is
  a recent one, is shown in its place (offered in Settings, never asked on
  update). API level 9.

- Sleep and readiness scores, 0–100, on the Night page (open one to see its
  parts) and on Trends. The parts and their weights are the ones recovered
  from Oura's scores; how each part is scored is Open Ring's own, so the
  numbers are comparable night to night but are not Oura's. Readiness is
  marked provisional until two weeks of nights form the baselines, and
  leaves out what it has no data for. API level 8.

- Sleep stages for every night: where the ring sent no hypnogram of its
  own, deep, light, REM and awake are estimated from the night's heart
  beats, motion and temperature by upstream's sleep stager (staged once in
  the background, newest night first, and said to be an estimate). The
  Night page shows the time and share of each stage, how long it took to
  fall asleep, time awake after falling asleep, how often you woke, when
  REM first came and the longest deep sleep; Trends adds deep and REM
  sleep and a typical night's stage mix. API level 7.

- Health Connect, beyond steps (Settings → Health Connect, each kind
  allowed separately; an install sharing steps keeps doing so and is
  offered the rest):
  - workouts from a watch or a workout app name the ring's at the same
    time, and one the ring missed is added with the ring's heart rate,
    effort and calories;
  - a measured weight, when newer than the ring profile's, sets the
    calorie estimate, and weight has a trend on Trends;
  - distance: measured where the phone has it, else from steps;
  - a watch's active calories beside the ring's.
- Trends: steps a day; Activity: steps over the last week. API level 6.

- Activity: a new tab with active and light time by the hour, active
  calories (by the weight in the ring's profile), and workouts: the ones the
  ring detects itself (with exercise heart rate on) and sustained effort
  found from movement, each named as what it looks like (run, walk,
  strength…), a guess said as one. Steps aren't counted yet: nothing upstream
  reads the ring's step events, which are kept for when it can.
- Ring: the measurements the ring takes (daytime and exercise heart rate,
  steps, SpO2, …), read and switched from the app; Advanced: re-decode by
  hand, and a factory reset confirmed by the ring's serial. API level 5.
- Settings: temperature in °C or °F.
- Steps, as an estimate: each hour averages the estimates it has, from the
  ring's motion (its gait records), from its intensity, and from the
  phone's own count in Health Connect when you turn on "Phone steps" in
  Settings (off by default). Each source shows on the Activity page.
- Notifications when the ring's battery falls to 20 %, 10 % and 5 % (once
  each, checked after every sync; charging re-arms them).
- Fixed: a ring operation right after another could lose its connection to
  the first one's late disconnect.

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
