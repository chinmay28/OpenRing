# Licensing

## The short version

- **Open Ring is free software under the GNU Affero General Public License
  v3.0** (`AGPL-3.0-only`, see [LICENSE](./LICENSE)). You may use, study,
  change and share it on those terms, including §13: if you run a modified
  version for other people over a network (`openring serve` is one), offer
  them its source.
- **It is built on open_oura, which is MIT-licensed.** Upstream's code
  (`crates/`, `docs/`, `tools/`) stays available under the MIT License; its
  notice is in the repository's [`NOTICE`](../NOTICE) and in every build's
  third-party notices.
- **The maintainer also distributes Open Ring under other terms.** As the
  copyright holder of `openring/`, with every contributor's grant under the
  [CLA](./CLA.md), the maintainer may publish builds whose terms the AGPL
  doesn't allow (an app store's, for example). Those builds don't change your
  rights to the AGPL source.
- **The name and logo aren't licensed under the AGPL.** See below.

## Why it's set up this way

A licence binds the people who *receive* the code, not the people who own it.
The maintainer can therefore ship the project's own code under any terms, but
only code the project owns, or code whose licence allows it. Three things
keep that true:

1. **The CLA.** Contributors keep ownership of their work and grant the
   maintainer (and successors) the right to relicense it. Each contributor
   signs once, on their first pull request (`.github/workflows/cla.yml`).
   Every commit also carries a DCO `Signed-off-by` (`.github/workflows/dco.yml`).
2. **Permissive dependencies only.** Third-party code can't be relicensed, so
   anything that ships must be under a permissive licence (MIT, BSD, ISC,
   Apache-2.0, …). Copyleft dependencies (GPL, LGPL, AGPL, MPL) are refused.
   `licenses/` (Go) enforces this across the engine's Rust crates (for every
   target a build ships for), the web client's npm packages and the Android
   shell's Gradle dependencies, in CI (`openring-ci.yml`, "Dependency
   licences").
3. **Notices travel with every build.** Permissive licences still require
   their text to accompany the software. The web build writes
   `third-party-notices.txt` (`go run -C licenses . notices …`, the web
   client's `prebuild`), the engine serves it with the pages, and the
   Settings page links it, in the app and on a server alike.

## Name and logo

"Open Ring" and its logo identify the maintainer's builds. The AGPL covers
the code, not the name. You're welcome to fork, but a fork that's distributed
or offered as a service must use a different name and icon, so nobody
mistakes it for the original. Saying your project is "based on Open Ring" is
fine. Open Ring is not made or endorsed by Oura Health, and "Oura" is theirs.

## Contributing

Sign off every commit (`git commit -s`), and sign the CLA once when the bot
asks on your first pull request. Changes to upstream's code go to upstream.

*This page explains the project's intent; it isn't legal advice, and the
[LICENSE](./LICENSE) and [CLA](./CLA.md) texts govern.*
