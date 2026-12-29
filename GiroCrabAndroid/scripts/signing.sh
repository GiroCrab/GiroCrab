#!/usr/bin/env bash
# Stable signing key of the Android alpha APK (#3159). Lives only on the maintainer's Mac:
# keystore in ~/.girocrab-signing/, password in the login keychain, nothing in the repo or in CI.
#
#   signing.sh init      create key + keystore once (refuses to overwrite)
#   signing.sh info      SHA-256 fingerprint of the key (for the release notes)
#   signing.sh build     build the signed APK to dist/GiroCrab-Android-alpha.apk (used by notarize.sh --android)
#                        GIROCRAB_ANDROID_APK=<file> writes it there instead.
#
# A fresh `init` (new Mac, lost keychain item) changes the fingerprint: then also update the SHA-256 in the
# release notes (.github/workflows/release.yml, "Android-Signatur") and tell users (they must reinstall once).
# The keystore password reaches keytool/gradle as an argument or env variable (briefly visible in `ps`):
# acceptable on the single-user maintainer Mac.
#
# BACK UP ~/.girocrab-signing/ AND the keychain item: without the key no installed alpha can be updated again.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
DIR="${GIROCRAB_ANDROID_SIGNING_DIR:-$HOME/.girocrab-signing}"
KEYSTORE="$DIR/android-release.jks"
SERVICE="girocrab-android-keystore"
ALIAS="girocrab"

# apksigner reads v2 signatures (minSdk 26 has no v1/JAR signature, keytool -jarfile would show nothing).
apksigner() {
  local sdk="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Library/Android/sdk}}" tool
  tool="$(type -P apksigner || ls -d "$sdk"/build-tools/*/apksigner 2>/dev/null | sort -V | tail -1)"
  [ -n "$tool" ] || { echo "error: apksigner not found (install Android build-tools, set ANDROID_HOME)" >&2; return 1; }
  "$tool" "$@"
}

password() { security find-generic-password -s "$SERVICE" -a "$ALIAS" -w 2>/dev/null; }

# APK-Version: versionName bevorzugt aus `GIROCRAB_VERSION` (der Release-Aufruf
# `notarize.sh --upload <tag> --android` exportiert das Release-Tag, BEVOR der Tag
# existiert — ein `git describe` würde den VORGÄNGER stempeln, #3197 review); sonst
# aus dem letzten v*-Tag. versionCode aus der Commit-Anzahl, shallow-sicher.
version_name() {
  local tag
  if [ -n "${GIROCRAB_VERSION:-}" ]; then echo "${GIROCRAB_VERSION#v}"; return 0; fi
  tag="$(git -C "$ROOT" describe --tags --match 'v*' --abbrev=0 2>/dev/null || true)"
  if [ -n "$tag" ]; then echo "${tag#v}"; else echo "0.1.0"; fi
}
version_code() {
  # Flacher Klon: `rev-list --count` zählt dann nur die geladenen Commits und liefert
  # einen ZU KLEINEN Code — ein Update wäre als Downgrade abgelehnt (#3197 review).
  # Erst historie nachholen, sonst ablehnen, statt still zu stempeln.
  if [ "$(git -C "$ROOT" rev-parse --is-shallow-repository 2>/dev/null)" = "true" ]; then
    git -C "$ROOT" fetch --unshallow --tags -q 2>/dev/null || true
    if [ "$(git -C "$ROOT" rev-parse --is-shallow-repository 2>/dev/null)" = "true" ]; then
      echo "error: flacher Git-Klon ohne volle Historie — versionCode wäre zu klein (git fetch --unshallow)" >&2
      echo 1
      return 1
    fi
  fi
  git -C "$ROOT" rev-list --count HEAD 2>/dev/null || echo 1
}

case "${1:-}" in
  init)
    [ ! -e "$KEYSTORE" ] || { echo "error: $KEYSTORE exists; refusing to overwrite the signing key" >&2; exit 1; }
    mkdir -p "$DIR" && chmod 700 "$DIR"
    pw="$(openssl rand -base64 24 | tr -d '/+=\n')"
    security add-generic-password -s "$SERVICE" -a "$ALIAS" -w "$pw" -T /usr/bin/security
    keytool -genkeypair -keystore "$KEYSTORE" -storetype PKCS12 -storepass "$pw" -keypass "$pw" \
      -alias "$ALIAS" -keyalg RSA -keysize 4096 -validity 36500 -dname "CN=GiroCrab Android, O=GiroCrab"
    chmod 600 "$KEYSTORE"
    echo "==> Key created: $KEYSTORE (password in keychain item '$SERVICE'). Back both up."
    ;;
  info)
    keytool -list -v -keystore "$KEYSTORE" -storepass "$(password)" -alias "$ALIAS" | grep -E 'SHA256:|Gültig|Valid'
    ;;
  build)
    [ -f "$KEYSTORE" ] || { echo "error: no keystore; run: GiroCrabAndroid/scripts/signing.sh init" >&2; exit 1; }
    "$ROOT/GiroCrabAndroid/scripts/build-rust-android.sh"
    pw="$(password)" || { echo "error: keychain item '$SERVICE' not found" >&2; exit 1; }
    (cd "$ROOT/GiroCrabAndroid" && GIROCRAB_ANDROID_KEYSTORE="$KEYSTORE" GIROCRAB_ANDROID_KEYSTORE_PASSWORD="$pw" \
      GIROCRAB_ANDROID_VERSION_NAME="$(version_name)" GIROCRAB_ANDROID_VERSION_CODE="$(version_code)" \
      ./gradlew assembleDebug --console=plain -q)
    apk="${GIROCRAB_ANDROID_APK:-$ROOT/dist/GiroCrab-Android-alpha.apk}"
    mkdir -p "$(dirname "$apk")"
    cp "$ROOT/GiroCrabAndroid/app/build/outputs/apk/debug/app-debug.apk" "$apk"
    certs="$(apksigner verify --print-certs "$apk")" || { echo "error: APK signature check failed" >&2; exit 1; }
    echo "$certs" | grep -i 'SHA-256 digest' || { echo "error: no certificate fingerprint in APK" >&2; exit 1; }
    echo "==> Compare with the fingerprint in the release notes (signing.sh info)."
    ;;
  *) echo "usage: $0 init|info|build" >&2; exit 2 ;;
esac
