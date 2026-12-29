#!/usr/bin/env bash
# Cross-compiles girocrab-core for Android (cargo-ndk) and generates the UniFFI Kotlin bindings.
#
#   GiroCrabAndroid/app/src/main/jniLibs/<abi>/libgirocrab_core.so
#   GiroCrabAndroid/app/src/main/generated/uniffi/girocrab_core/girocrab_core.kt
#
# Both paths are what GiroCrabAndroid/app/build.gradle.kts reads (sourceSets["main"]).
#
# The Kotlin bindings are generated from a *debug* build of the same crate: with --debug the
# library just built for the first ABI, otherwise an extra one for the host.
# UniFFI reads its metadata from the ELF symbol table; profile.release sets
# strip = "symbols", so generating from the release library (host or Android)
# fails with "No UniFFI metadata found". The metadata is source-derived, so the
# debug host build produces exactly the bindings that belong to the release .so.
#
# Requires: rustup targets (added automatically), `GiroCrabAndroid/scripts/install-cargo-ndk.sh`, and
# an NDK at ANDROID_NDK_HOME / ANDROID_NDK_ROOT / $ANDROID_SDK_ROOT/ndk/<newest>.
#
# Usage:
#   GiroCrabAndroid/scripts/build-rust-android.sh                   # three ABIs, release
#   GiroCrabAndroid/scripts/build-rust-android.sh --debug           # unoptimised
#   GiroCrabAndroid/scripts/build-rust-android.sh --abi arm64-v8a   # repeatable
#   GiroCrabAndroid/scripts/build-rust-android.sh --bindings-only   # only regenerate Kotlin
#   GiroCrabAndroid/scripts/build-rust-android.sh --check           # only verify the outputs
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
APP="$ROOT/GiroCrabAndroid/app/src/main"
JNI_DIR="$APP/jniLibs"
GEN_DIR="$APP/generated"
CRATE=girocrab-core
LIB=girocrab_core
TARGET_DIR="${GIROCRAB_ANDROID_TARGET_DIR:-$ROOT/target}/android"
HOST_DIR="${GIROCRAB_ANDROID_TARGET_DIR:-$ROOT/target}/host"
UNIFFI_BINDGEN="${UNIFFI_BINDGEN:-}"

ALL_ABIS=(arm64-v8a armeabi-v7a x86_64)
PROFILE=release
BUILD_FLAGS=()
ABIS=()
BINDINGS_ONLY=0
CHECK_ONLY=0

while (( $# )); do
  case "$1" in
    --debug) PROFILE=debug ;;
    --abi)
      [[ $# -ge 2 ]] || { echo "--abi needs a value" >&2; exit 2; }
      ABIS+=("$2"); shift ;;
    --bindings-only) BINDINGS_ONLY=1 ;;
    --check) CHECK_ONLY=1 ;;
    -h|--help) sed -n '2,26p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
  shift
done

[[ "$PROFILE" == release ]] && BUILD_FLAGS+=(--release)
(( ${#ABIS[@]} )) || ABIS=("${ALL_ABIS[@]}")

rust_target_for_abi() {
  case "$1" in
    arm64-v8a) echo aarch64-linux-android ;;
    armeabi-v7a) echo armv7-linux-androideabi ;;
    x86_64) echo x86_64-linux-android ;;
    *) echo "unknown ABI: $1" >&2; return 2 ;;
  esac
}

so_path() { echo "$JNI_DIR/$1/lib$LIB.so"; }
kt_file() { echo "$GEN_DIR/uniffi/$LIB/$LIB.kt"; }

# Verifies the outputs of the ABIs this invocation asked for. A --bindings-only
# run skips the native builds, so it must not require their files.
check_outputs() {
  local rc=0 abi so kt
  if (( ! BINDINGS_ONLY )); then
    for abi in "${ABIS[@]}"; do
      so="$(so_path "$abi")"
      if [[ -f "$so" ]]; then
        printf 'ok      %-12s %s\n' "$abi" "$(du -h "$so" | cut -f1)"
      else
        printf 'missing %-12s %s\n' "$abi" "$so"; rc=1
      fi
    done
  fi
  kt="$(kt_file)"
  if [[ -f "$kt" ]]; then
    printf 'ok      bindings     %s\n' "$kt"
  else
    printf 'missing bindings     %s\n' "$kt"; rc=1
  fi
  return $rc
}

if (( CHECK_ONLY )); then
  check_outputs || { echo "android-rust: run GiroCrabAndroid/scripts/build-rust-android.sh" >&2; exit 1; }
  echo "android-rust: ready"
  exit 0
fi

# --- NDK ---------------------------------------------------------------------
if [[ -z "${ANDROID_NDK_HOME:-}" && -z "${ANDROID_NDK_ROOT:-}" ]]; then
  for sdk in "${ANDROID_SDK_ROOT:-}" "${ANDROID_HOME:-}"; do
    [[ -n "$sdk" && -d "$sdk/ndk" ]] || continue
    export ANDROID_NDK_HOME="$sdk/ndk/$(ls -1 "$sdk/ndk" | sort -V | tail -1)"
    break
  done
fi
NDK="${ANDROID_NDK_HOME:-${ANDROID_NDK_ROOT:-}}"
if [[ -z "$NDK" || ! -d "$NDK" ]]; then
  echo "error: Android NDK not found — set ANDROID_NDK_HOME" >&2
  exit 1
fi
export ANDROID_NDK_HOME="$NDK"

command -v cargo-ndk >/dev/null || {
  printf 'cargo-ndk missing: %q\n' "$ROOT/GiroCrabAndroid/scripts/install-cargo-ndk.sh" >&2
  exit 1
}
echo "==> NDK: $NDK"

# --- Rust targets ------------------------------------------------------------
if command -v rustup >/dev/null 2>&1; then
  installed="$(rustup target list --installed)"
  missing=()
  for abi in "${ABIS[@]}"; do
    t="$(rust_target_for_abi "$abi")"
    grep -Fxq "$t" <<<"$installed" || missing+=("$t")
  done
  (( ${#missing[@]} )) && rustup target add "${missing[@]}"
fi

cd "$ROOT"
# The root build.rs would build the xcframework/Swift app; not needed here.
export GIROCRAB_SKIP_SWIFT=1

if (( ! BINDINGS_ONLY )); then
  # Wipe first: a library left over from an earlier all-ABI run would otherwise
  # be packaged next to freshly generated bindings and fail UniFFI's API check.
  rm -rf "$JNI_DIR"
  mkdir -p "$JNI_DIR"
  ALIGN_FLAG='-C link-arg=-Wl,-z,max-page-size=16384'
  US=$'\x1f'
  ALIGN_ENCODED="-C${US}link-arg=-Wl,-z,max-page-size=16384"
  # Compiling the core itself keeps one CPU core busy, so two ABIs build side by side. Not all
  # three: each needs up to 6 GB of memory, and a GitHub runner has 16 GB. Each has its own
  # target directory: Cargo locks a shared one and they would wait for each other.
  PARALLEL=2
  build_abi() {
    local abi="$1"
    # Android 15+ requires 16 KB ELF LOAD segment alignment for 64-bit ABIs; NDK r27
    # still defaults to 4 KB unless max-page-size=16384 is passed explicitly.
    # Append to whichever flag source Cargo actually uses, and only when that source
    # is already set: exporting an unset RUSTFLAGS or CARGO_ENCODED_RUSTFLAGS would
    # shadow build.rustflags and target-specific flags from Cargo configuration.
    # Encoded flags are split only on 0x1f (not whitespace), so "-C link-arg=..."
    # must be encoded as two separate elements there.
    case "$abi" in
      arm64-v8a|x86_64)
        if [[ ${CARGO_ENCODED_RUSTFLAGS+x} ]]; then
          export CARGO_ENCODED_RUSTFLAGS="${CARGO_ENCODED_RUSTFLAGS:+$CARGO_ENCODED_RUSTFLAGS$US}$ALIGN_ENCODED"
        elif [[ ${RUSTFLAGS+x} ]]; then
          export RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }$ALIGN_FLAG"
        fi
        ;;
    esac
    # ${arr[@]+"${arr[@]}"}: an empty array (--debug) is "unbound" for bash 3.2 under set -u.
    cargo ndk -t "$abi" -P 26 -o "$JNI_DIR" build -p "$CRATE" --lib \
      ${BUILD_FLAGS[@]+"${BUILD_FLAGS[@]}"} --target-dir "$TARGET_DIR/$abi"
  }
  LOG_DIR="$(mktemp -d "${TMPDIR:-/tmp}/girocrab-android.XXXXXX")"
  PIDS=()
  # Ctrl-C or an error must not leave compilers running in the background: with job control
  # each build is a process group of its own, so the kill reaches Cargo and rustc too.
  set -m
  trap 'for pid in ${PIDS[@]+"${PIDS[@]}"}; do kill -- "-$pid" 2>/dev/null || true; done; wait; rm -rf "$LOG_DIR"' EXIT
  echo "==> Building $CRATE ($PROFILE) for ${ABIS[*]}"
  for abi in "${ABIS[@]}"; do
    # The next one starts as soon as any build is done (bash 3.2 has no `wait -n`).
    while (( $(jobs -rp | wc -l) >= PARALLEL )); do sleep 1; done
    build_abi "$abi" >"$LOG_DIR/$abi" 2>&1 &
    PIDS+=("$!")
  done
  failed=()
  for i in "${!ABIS[@]}"; do
    wait "${PIDS[$i]}" || failed+=("${ABIS[$i]}")
    echo "==> ${ABIS[$i]}"
    cat "$LOG_DIR/${ABIS[$i]}"
  done
  PIDS=()
  set +m
  (( ${#failed[@]} == 0 )) || { echo "error: build failed for ${failed[*]}" >&2; exit 1; }
  for abi in "${ABIS[@]}"; do
    [[ -f "$(so_path "$abi")" ]] || { echo "error: $abi produced no $(so_path "$abi")" >&2; exit 1; }
  done
fi

# --- Kotlin bindings ---------------------------------------------------------
if [[ "$PROFILE" == debug ]] && (( ! BINDINGS_ONLY )); then
  METADATA_LIB="$(so_path "${ABIS[0]}")"
else
  echo "==> Building $CRATE for the host"
  cargo build -p "$CRATE" --lib --target-dir "$HOST_DIR"
  case "$(uname -s)" in
    Darwin) HOST_SUFFIX=dylib ;;
    *) HOST_SUFFIX=so ;;
  esac
  METADATA_LIB="$HOST_DIR/debug/lib$LIB.$HOST_SUFFIX"
fi
[[ -f "$METADATA_LIB" ]] || { echo "error: no library to read the UniFFI metadata from: $METADATA_LIB" >&2; exit 1; }
echo "==> Building uniffi-bindgen"
# not --release: it runs once, for about a second
cargo build -p uniffi-bindgen --bin uniffi-bindgen --target-dir "$HOST_DIR"

if [[ -z "$UNIFFI_BINDGEN" ]]; then
  UNIFFI_BINDGEN="$HOST_DIR/debug/uniffi-bindgen"
fi
# A stale file from an older uniffi version must not survive in Gradle's source set.
rm -rf "$GEN_DIR/uniffi"
mkdir -p "$GEN_DIR"
echo "==> Generating Kotlin bindings"
$UNIFFI_BINDGEN generate --language kotlin --no-format --out-dir "$GEN_DIR" "$METADATA_LIB"

echo
check_outputs
