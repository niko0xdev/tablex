#!/usr/bin/env bash
set -euo pipefail

# Builds TableX.app (arm64, amd64, or both) and optionally signs, notarises, and creates DMGs.
# Governance rule: `design-gallery` and test fixtures are NEVER included in the `.app` bundle.
#
# Usage:
#   ./packaging/macos/build_dmg.sh [--arch arm64|amd64|all]
#
# Defaults to `arm64` (or `$TARGET_ARCH` if set) so existing CI calls keep working unchanged.

ROOT_DIR="$(cd "$(dirname "$0")/../.." && pwd)"
DIST_DIR="$ROOT_DIR/dist"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT_DIR/target}"
APP_NAME="TableX.app"
APP_BUNDLE="$DIST_DIR/$APP_NAME"
INFO_PLIST="$ROOT_DIR/packaging/macos/Info.plist"
ICON_SOURCE="$ROOT_DIR/crates/design-system/assets/brand/tablex.png"

REQUESTED_ARCH="${TARGET_ARCH:-arm64}"
while [[ $# -gt 0 ]]; do
  case "$1" in
    --arch)
      if [[ $# -lt 2 ]]; then
        echo "ERROR: --arch requires a value (arm64, amd64, x86_64, or all)." >&2
        exit 1
      fi
      REQUESTED_ARCH="$2"
      shift 2
      ;;
    --arch=*)
      REQUESTED_ARCH="${1#--arch=}"
      shift
      ;;
    -h|--help)
      echo "Usage: $0 [--arch arm64|amd64|all]"
      exit 0
      ;;
    *)
      echo "ERROR: Unknown argument: $1" >&2
      echo "Usage: $0 [--arch arm64|amd64|all]" >&2
      exit 1
      ;;
  esac
done

case "$REQUESTED_ARCH" in
  arm64)
    ARCH_LIST=("arm64")
    ;;
  amd64|x86_64)
    ARCH_LIST=("amd64")
    ;;
  all)
    # Build amd64 first so dist/TableX.app finishes as the native arm64 bundle.
    ARCH_LIST=("amd64" "arm64")
    ;;
  *)
    echo "ERROR: Unsupported architecture '$REQUESTED_ARCH' (expected arm64, amd64, x86_64, or all)." >&2
    exit 1
    ;;
esac

# The DMG name carries the version from Info.plist, which must match the crate version.
VERSION="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$INFO_PLIST")"
CRATE_VERSION="$(cargo pkgid --package tablex)"
CRATE_VERSION="${CRATE_VERSION##*[@#]}"
if [[ "$VERSION" != "$CRATE_VERSION" ]]; then
  echo "ERROR: Info.plist version $VERSION does not match crate version $CRATE_VERSION" >&2
  exit 1
fi

if [[ -n "${NOTARY_KEYCHAIN_PROFILE:-}" && -z "${DEVELOPER_ID_APP:-}" ]]; then
  echo "ERROR: DEVELOPER_ID_APP is required for notarisation." >&2
  exit 1
fi

if [[ -n "${DEVELOPER_ID_APP:-}" || -n "${NOTARY_KEYCHAIN_PROFILE:-}" ]]; then
  if ! command -v cargo-about >/dev/null; then
    echo "ERROR: Install cargo-about to include dependency licences in the signed/notarised build." >&2
    exit 1
  fi
fi

build_arch() {
  local ARCH="$1"
  local RUST_TARGET PLIST_ARCH DMG_NAME DMG_PATH STAGING_DIR ARCH_DIR BIN_PATH ACTUAL_ARCH

  case "$ARCH" in
    arm64)
      RUST_TARGET="aarch64-apple-darwin"
      PLIST_ARCH="arm64"
      ;;
    amd64)
      RUST_TARGET="x86_64-apple-darwin"
      PLIST_ARCH="x86_64"
      ;;
    *)
      echo "ERROR: Internal error: unexpected arch '$ARCH'" >&2
      exit 1
      ;;
  esac

  DMG_NAME="TableX-$VERSION-$ARCH.dmg"
  DMG_PATH="$DIST_DIR/$DMG_NAME"
  STAGING_DIR="$DIST_DIR/dmg-staging-$ARCH"
  ARCH_DIR="$DIST_DIR/$ARCH"

  echo "==> [$ARCH] Building locked release binary $VERSION ($RUST_TARGET; excluding design-gallery)..."
  cargo build --release --locked --package tablex --bin tablex --target "$RUST_TARGET"

  BIN_PATH="$TARGET_DIR/$RUST_TARGET/release/tablex"
  if [[ ! -f "$BIN_PATH" ]]; then
    echo "ERROR: release binary not found at $BIN_PATH" >&2
    exit 1
  fi

  ACTUAL_ARCH="$(lipo -archs "$BIN_PATH")"
  if [[ "$ACTUAL_ARCH" != "$PLIST_ARCH" ]]; then
    echo "ERROR: Expected binary arch '$PLIST_ARCH' for $BIN_PATH, got '$ACTUAL_ARCH'" >&2
    exit 1
  fi

  rm -rf "$APP_BUNDLE" "$ARCH_DIR" "$STAGING_DIR" "$DMG_PATH" "$DMG_PATH.sha256"
  mkdir -p "$APP_BUNDLE/Contents/MacOS" "$APP_BUNDLE/Contents/Resources"

  cp "$BIN_PATH" "$APP_BUNDLE/Contents/MacOS/tablex"
  chmod 0755 "$APP_BUNDLE/Contents/MacOS/tablex"
  cp "$INFO_PLIST" "$APP_BUNDLE/Contents/Info.plist"
  /usr/libexec/PlistBuddy -c "Set :LSArchitecturePriority:0 $PLIST_ARCH" "$APP_BUNDLE/Contents/Info.plist"

  local LICENCES_DIR="$APP_BUNDLE/Contents/Resources/Licences"
  local ASSETS_DIR="$ROOT_DIR/crates/design-system/assets"
  mkdir -p "$LICENCES_DIR"
  cp "$ROOT_DIR/LICENSE" "$LICENCES_DIR/TableX.txt"
  cp "$ASSETS_DIR/fonts/"OFL-*.txt "$LICENCES_DIR/"
  cp "$ASSETS_DIR/engines/README.md" "$LICENCES_DIR/DatabaseEngineMarks.md"

  if [[ -n "${DEVELOPER_ID_APP:-}" || -n "${NOTARY_KEYCHAIN_PROFILE:-}" ]]; then
    cargo about generate --locked --fail --target "$RUST_TARGET" \
      --manifest-path "$ROOT_DIR/crates/app/Cargo.toml" \
      --config "$ROOT_DIR/packaging/macos/dependency-licences.toml" \
      --output-file "$LICENCES_DIR/RustDependencies.html" \
      "$ROOT_DIR/packaging/macos/dependency-licences.hbs"
  fi

  # Produce Finder and Dock representations from the same mark shown inside the app.
  (
    ICON_WORK="$(mktemp -d)"
    trap 'rm -rf "$ICON_WORK"' EXIT
    mkdir "$ICON_WORK/TableX.iconset"
    for SIZE in 16 32 128 256 512; do
      sips -z "$SIZE" "$SIZE" "$ICON_SOURCE" \
        --out "$ICON_WORK/TableX.iconset/icon_${SIZE}x${SIZE}.png" >/dev/null
      sips -z "$((SIZE * 2))" "$((SIZE * 2))" "$ICON_SOURCE" \
        --out "$ICON_WORK/TableX.iconset/icon_${SIZE}x${SIZE}@2x.png" >/dev/null
    done
    iconutil --convert icns "$ICON_WORK/TableX.iconset" \
      --output "$APP_BUNDLE/Contents/Resources/TableX.icns"
  )

  if [[ -n "${DEVELOPER_ID_APP:-}" ]]; then
    echo "==> [$ARCH] Signing with Developer ID + Hardened Runtime..."
    codesign --force --options runtime --timestamp \
      --entitlements "$ROOT_DIR/packaging/macos/entitlements.plist" \
      --sign "$DEVELOPER_ID_APP" \
      "$APP_BUNDLE"
    codesign --verify --deep --strict --verbose=2 "$APP_BUNDLE"
  else
    echo "==> [$ARCH] Ad-hoc signing locally (set DEVELOPER_ID_APP for release distribution)..."
    codesign --force --sign - "$APP_BUNDLE"
  fi

  mkdir -p "$ARCH_DIR"
  ditto "$APP_BUNDLE" "$ARCH_DIR/$APP_NAME"

  # The image holds the signed app and an Applications link, so users can drag to install.
  echo "==> [$ARCH] Staging DMG contents..."
  mkdir -p "$STAGING_DIR"
  ditto "$APP_BUNDLE" "$STAGING_DIR/$APP_NAME"
  ln -s /Applications "$STAGING_DIR/Applications"

  echo "==> [$ARCH] Creating compressed DMG..."
  hdiutil create -volname "TableX" -srcfolder "$STAGING_DIR" -ov -format UDZO "$DMG_PATH" >/dev/null
  rm -rf "$STAGING_DIR"

  if [[ -n "${DEVELOPER_ID_APP:-}" ]]; then
    echo "==> [$ARCH] Signing DMG with Developer ID..."
    codesign --force --timestamp --sign "$DEVELOPER_ID_APP" "$DMG_PATH"
    codesign --verify --verbose=2 "$DMG_PATH"
  fi

  if [[ -n "${DEVELOPER_ID_APP:-}" && -n "${NOTARY_KEYCHAIN_PROFILE:-}" ]]; then
    echo "==> [$ARCH] Notarising & stapling DMG..."
    xcrun notarytool submit "$DMG_PATH" --keychain-profile "$NOTARY_KEYCHAIN_PROFILE" --wait
    xcrun stapler staple "$DMG_PATH"
    xcrun stapler validate "$DMG_PATH"
    spctl --assess --type open --context context:primary-signature -v "$DMG_PATH"
  fi

  # Run from the DMG's folder so the checksum file names the DMG only, never a local path,
  # and `shasum -a 256 -c` works next to the downloaded file.
  echo "==> [$ARCH] Computing SHA-256 checksums..."
  (cd "$DIST_DIR" && shasum -a 256 "$DMG_NAME" > "$DMG_NAME.sha256")

  echo "==> [$ARCH] Bundle size report:"
  du -sh "$ARCH_DIR/$APP_NAME" "$DMG_PATH"
  cat "$DMG_PATH.sha256"
}

for TARGET_A in "${ARCH_LIST[@]}"; do
  build_arch "$TARGET_A"
done
