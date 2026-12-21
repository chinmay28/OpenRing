#!/usr/bin/env bash
# Build the Open Ring Android app: build the web client (the engine embeds
# web/dist), cross-compile the Rust engine for each ABI
# into app/src/main/jniLibs/<abi>/libopenring_engine.so, build the host
# engine RealEngineTest drives, then run Gradle with the version stamped in.
#
#   openring/scripts/build-android.sh [gradle tasks…]   # default: assembleDebug
#
# Needs: rustup (it adds the Android targets), the Android SDK with an NDK
# (ANDROID_HOME or ANDROID_SDK_ROOT; ANDROID_NDK_HOME picks one NDK), node,
# and a JDK 17+.
#
# Why bionic and not musl: the engine links SQLite (C, bundled by rusqlite),
# so it needs the target's C compiler anyway; the NDK's is bionic's, whose
# localtime honours TZ, and bionic's syscalls are the ones Android's app
# seccomp filter allows (musl's x86_64 build uses some it kills).
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
openring="$(dirname "$here")"
android="$openring/android"
min_api=26

sdk="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"
ndk="${ANDROID_NDK_HOME:-}"
if [[ -z "$ndk" && -n "$sdk" && -d "$sdk/ndk" ]]; then
  ndk="$(ls -d "$sdk"/ndk/* 2>/dev/null | sort -V | tail -n 1)"
fi
if [[ -z "$ndk" || ! -d "$ndk" ]]; then
  echo "build-android: no NDK; set ANDROID_NDK_HOME or install one into \$ANDROID_HOME/ndk" >&2
  exit 1
fi
case "$(uname -s)" in
  Linux) host=linux-x86_64 ;;
  Darwin) host=darwin-x86_64 ;;
  *) echo "build-android: unsupported build host $(uname -s)" >&2; exit 1 ;;
esac
bin="$ndk/toolchains/llvm/prebuilt/$host/bin"

# The version: one line each of version, patch (versionCode), upstream rev.
mapfile -t v < <(node "$here/version.mjs" --all)
export OPENRING_VERSION="${v[0]}" OPENRING_UPSTREAM_REV="${v[2]}"
echo "build-android: $OPENRING_VERSION (open_oura ${OPENRING_UPSTREAM_REV:0:7}), NDK $(basename "$ndk")"

# The web client first: a release engine embeds web/dist as it is now.
(cd "$openring/web" && npm ci --no-audit --no-fund && npm run build)

# abi:rust-target pairs.
for pair in arm64-v8a:aarch64-linux-android x86_64:x86_64-linux-android; do
  abi="${pair%%:*}" target="${pair#*:}"
  rustup target add "$target" >/dev/null
  t="${target//-/_}"
  T="$(echo "$t" | tr '[:lower:]' '[:upper:]')"
  export "CARGO_TARGET_${T}_LINKER=$bin/${target}${min_api}-clang"
  export "CC_${t}=$bin/${target}${min_api}-clang"
  export "AR_${t}=$bin/llvm-ar"
  (cd "$openring" && cargo build --release --locked --target "$target" --bin openring-engine)
  mkdir -p "$android/app/src/main/jniLibs/$abi"
  cp "$openring/target/$target/release/openring-engine" "$android/app/src/main/jniLibs/$abi/libopenring_engine.so"
  "$bin/llvm-strip" "$android/app/src/main/jniLibs/$abi/libopenring_engine.so"
done

# The host engine, for :core's RealEngineTest.
(cd "$openring" && cargo build --locked --bin openring-engine)

cd "$android"
# Maven Central now and then answers a shared address (a CI runner's) with
# 429, too many requests, while Gradle fetches dependencies. That is not the
# build's failure: wait and try again, twice. Anything else fails at once.
log="$(mktemp)"
trap 'rm -f "$log"' EXIT
for attempt in 1 2 3; do
  if ./gradlew --no-daemon \
    -Popenring.versionName="${v[0]#v}" \
    -Popenring.versionCode="${v[1]}" \
    -Popenring.upstreamRev="${v[2]}" \
    "${@:-assembleDebug}" 2>&1 | tee "$log"; then
    exit 0
  fi
  if [[ "$attempt" == 3 ]] || ! grep -q "status code 429" "$log"; then
    exit 1
  fi
  echo "build-android: the package registry is rate-limiting (429); again in $((attempt * 60)) s" >&2
  sleep "$((attempt * 60))"
done
