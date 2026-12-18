#!/usr/bin/env node
/**
 * The one place Open Ring's version is assembled (as in CountRoster).
 *
 * Scheme: vYEAR.MONTH.PATCH, a calendar version taken entirely from the
 * commit being built, never from the build clock:
 *
 *   - YEAR.MONTH is the month of HEAD's committer date, in UTC. It moves to a
 *     new month by itself, with the first commit made in it.
 *   - PATCH is `git rev-list --count HEAD`: the whole repository's commit
 *     count, upstream open_oura's commits included. Upstream is *merged*,
 *     never rebased, so the count only grows (Android's versionCode relies on
 *     that) and a shipped version keeps its meaning.
 *
 * The same commit always builds the same version. The month is not
 * zero-padded, which keeps the string valid semver.
 *
 * It also names the upstream commit the build's crates come from: the merge
 * base of HEAD and `upstream/main` (a remote named `upstream` pointing at
 * https://github.com/Th0rgal/open_oura), or `unknown` without one.
 *
 * Usage:
 *   node openring/scripts/version.mjs              # v2026.12.153
 *   node openring/scripts/version.mjs --patch      # 153
 *   node openring/scripts/version.mjs --upstream   # ef5d6c3
 *   node openring/scripts/version.mjs --all        # version, patch, upstream; one per line
 *   node openring/scripts/version.mjs --cargo-env  # OPENRING_VERSION=… and OPENRING_UPSTREAM_REV=…,
 *                                                 # for `env $(… --cargo-env) cargo build`
 */
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { dirname, resolve } from 'node:path';

const repoRoot = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..');

/** Run git in the repo root; null if it fails (no repo, no git, no such ref). */
function git(args) {
  try {
    return execFileSync('git', args, {
      cwd: repoRoot,
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'ignore'],
    }).trim();
  } catch {
    return null;
  }
}

/** YEAR and MONTH of HEAD's committer date, in UTC; 0.0 with no git to ask. */
export function yearMonth() {
  const seconds = Number(git(['log', '-1', '--format=%ct', 'HEAD']));
  if (!Number.isFinite(seconds) || seconds <= 0) return { year: 0, month: 0 };
  const d = new Date(seconds * 1000);
  return { year: d.getUTCFullYear(), month: d.getUTCMonth() + 1 };
}

/**
 * The commit count on HEAD, or '0' when it can't be known: no repo, no git,
 * or a shallow clone. A `--depth 1` clone answers rev-list with `1`, a
 * plausible lie; patch 0 is visibly an unstamped build instead. Release
 * checkouts need the whole graph (`fetch-depth: 0`).
 */
export function commitCount() {
  if (git(['rev-parse', '--is-shallow-repository']) === 'true') {
    process.emitWarning('shallow git clone: reporting patch 0. Fetch the full history for a real version.');
    return '0';
  }
  return git(['rev-list', '--count', 'HEAD']) ?? '0';
}

/** The short hash of the open_oura commit HEAD is built on, or 'unknown'. */
export function upstreamRev() {
  const base = git(['merge-base', 'HEAD', 'upstream/main']);
  return base ? base.slice(0, 7) : 'unknown';
}

export function appVersion() {
  const { year, month } = yearMonth();
  return `v${year}.${month}.${commitCount()}`;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const arg = process.argv[2];
  const out = {
    '--patch': () => [commitCount()],
    '--upstream': () => [upstreamRev()],
    '--all': () => [appVersion(), commitCount(), upstreamRev()],
    '--cargo-env': () => [`OPENRING_VERSION=${appVersion()}`, `OPENRING_UPSTREAM_REV=${upstreamRev()}`],
  }[arg] ?? (() => [appVersion()]);
  process.stdout.write(out().join('\n') + '\n');
}
