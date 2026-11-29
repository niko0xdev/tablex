#!/usr/bin/env bash
set -euo pipefail

# Builds TableX.app (ARM64 release) and optionally signs, notarises, and creates a DMG.
# Governance rule: `design-gallery` and test fixtures are NEVER included in the `.app` bundle.

ROOT_DIR="$(cd "$(dirname "$0")/../.." && pwd)"
DIST_DIR="$ROOT_DIR/dist"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT_DIR/target}"
APP_NAME="TableX.app"
APP_BUNDLE="$DIST_DIR/$APP_NAME"
INFO_PLIST="$ROOT_DIR/packaging/macos/Info.plist"
ICON_SOURCE="$ROOT_DIR/crates/design-system/assets/brand/tablex.png"

# The DMG name carries the version from Info.plist, which must match the crate version.
VERSION="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$INFO_PLIST")"
CRATE_VERSION="$(cargo pkgid --package tablex)"
CRATE_VERSION="${CRATE_VERSION##*[@#]}"
if [[ "$VERSION" != "$CRATE_VERSION" ]]; then
  echo "ERROR: Info.plist version $VERSION does not match crate version $CRATE_VERSION" >&2
  exit 1
fi

DMG_NAME="TableX-$VERSION-arm64.dmg"
DMG_PATH="$DIST_DIR/$DMG_NAME"
STAGING_DIR="$DIST_DIR/dmg-staging"

if [[ -n "${NOTARY_KEYCHAIN_PROFILE:-}" ]]; then
  if [[ -z "${DEVELOPER_ID_APP:-}" ]]; then
    echo "ERROR: DEVELOPER_ID_APP is required for notarisation." >&2
    exit 1
  fi
  if ! command -v cargo-about >/dev/null; then
    echo "ERROR: Install cargo-about to include dependency licences in the notarised build." >&2
    exit 1
  fi
fi

echo "==> Building locked release binary $VERSION (tablex only; excluding design-gallery)..."
cargo build --release --locked --package tablex --bin tablex --target aarch64-apple-darwin

BIN_PATH="$TARGET_DIR/aarch64-apple-darwin/release/tablex"
if [[ ! -f "$BIN_PATH" ]]; then
  echo "ERROR: release binary not found at $BIN_PATH" >&2
  exit 1
fi

rm -rf "$APP_BUNDLE" "$STAGING_DIR" "$DMG_PATH" "$DMG_PATH.sha256"
mkdir -p "$APP_BUNDLE/Contents/MacOS" "$APP_BUNDLE/Contents/Resources"

cp "$BIN_PATH" "$APP_BUNDLE/Contents/MacOS/tablex"
chmod 0755 "$APP_BUNDLE/Contents/MacOS/tablex"
cp "$INFO_PLIST" "$APP_BUNDLE/Contents/Info.plist"

LICENCES_DIR="$APP_BUNDLE/Contents/Resources/Licences"
ASSETS_DIR="$ROOT_DIR/crates/design-system/assets"
mkdir -p "$LICENCES_DIR"
cp "$ROOT_DIR/LICENSE" "$LICENCES_DIR/TableX.txt"
cp "$ASSETS_DIR/fonts/"OFL-*.txt "$LICENCES_DIR/"
cp "$ASSETS_DIR/engines/README.md" "$LICENCES_DIR/DatabaseEngineMarks.md"

if [[ -n "${NOTARY_KEYCHAIN_PROFILE:-}" ]]; then
  cargo about generate --locked --fail --target aarch64-apple-darwin \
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
  echo "==> Signing with Developer ID + Hardened Runtime..."
  codesign --force --options runtime --timestamp \
    --entitlements "$ROOT_DIR/packaging/macos/entitlements.plist" \
    --sign "$DEVELOPER_ID_APP" \
    "$APP_BUNDLE"
  codesign --verify --deep --strict --verbose=2 "$APP_BUNDLE"
else
  echo "==> Ad-hoc signing locally (set DEVELOPER_ID_APP for release distribution)..."
  codesign --force --sign - "$APP_BUNDLE"
fi

# The image holds the signed app and an Applications link, so users can drag to install.
echo "==> Staging DMG contents..."
mkdir -p "$STAGING_DIR"
ditto "$APP_BUNDLE" "$STAGING_DIR/$APP_NAME"
ln -s /Applications "$STAGING_DIR/Applications"

echo "==> Creating compressed DMG..."
hdiutil create -volname "TableX" -srcfolder "$STAGING_DIR" -ov -format UDZO "$DMG_PATH" >/dev/null
rm -rf "$STAGING_DIR"

if [[ -n "${DEVELOPER_ID_APP:-}" && -n "${NOTARY_KEYCHAIN_PROFILE:-}" ]]; then
  echo "==> Signing & notarising DMG..."
  codesign --force --timestamp --sign "$DEVELOPER_ID_APP" "$DMG_PATH"
  xcrun notarytool submit "$DMG_PATH" --keychain-profile "$NOTARY_KEYCHAIN_PROFILE" --wait
  xcrun stapler staple "$DMG_PATH"
  xcrun stapler validate "$DMG_PATH"
  spctl --assess --type open --context context:primary-signature -v "$DMG_PATH"
fi

# Run from the DMG's folder so the checksum file names the DMG only, never a local path,
# and `shasum -a 256 -c` works next to the downloaded file.
echo "==> Computing SHA-256 checksums..."
(cd "$DIST_DIR" && shasum -a 256 "$DMG_NAME" > "$DMG_NAME.sha256")

echo "==> Bundle size report:"
du -sh "$APP_BUNDLE" "$DMG_PATH"
cat "$DMG_PATH.sha256"
