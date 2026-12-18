# Changelog

A `## vYEAR.MONTH.N` heading here, for the version a commit on `main` builds,
is what will release it (as in CountRoster). Nothing is released yet.

## Unreleased

- The Android shell: the BLE relay over Android's GATT, companion-device
  pairing, pairing a reset ring or importing its key, a ring screen with Sync
  now, background sync every 3 hours, the developer badge and the version.
- Named Open Ring, with the owner's artwork: launcher icon, hero and banner
  derived by `icons/`.
- `upstream-sync`: a weekly PR merging upstream open_oura.

- The engine: the open_oura crates behind a local HTTP API, with the BLE relay
  the Android shell will use, a sync job into oura-store, and `openring serve`
  for the desktop.
