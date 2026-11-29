#!/usr/bin/env bash
set -euo pipefail

# Builds Database Studio.app (ARM64 release) and optionally signs, notarises, and creates a DMG.
# Governance rule: `design-gallery` and test fixtures are NEVER included in the `.app` bundle.

ROOT_DIR="$(cd "$(dirname "$0")/../.." && pwd)"
DIST_DIR="$ROOT_DIR/dist"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT_DIR/target}"
APP_NAME="Database Studio.app"
APP_BUNDLE="$DIST_DIR/$APP_NAME"
INFO_PLIST="$ROOT_DIR/packaging/macos/Info.plist"

# The DMG name carries the version from Info.plist, which must match the crate version.
VERSION="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$INFO_PLIST")"
CRATE_VERSION="$(cargo pkgid --package database-studio)"
CRATE_VERSION="${CRATE_VERSION##*[@#]}"
if [[ "$VERSION" != "$CRATE_VERSION" ]]; then
  echo "ERROR: Info.plist version $VERSION does not match crate version $CRATE_VERSION" >&2
  exit 1
fi

DMG_NAME="Database-Studio-$VERSION-arm64.dmg"
DMG_PATH="$DIST_DIR/$DMG_NAME"
STAGING_DIR="$DIST_DIR/dmg-staging"

echo "==> Building locked release binary $VERSION (database-studio only; excluding design-gallery)..."
cargo build --release --locked --package database-studio --bin database-studio --target aarch64-apple-darwin

BIN_PATH="$TARGET_DIR/aarch64-apple-darwin/release/database-studio"
if [[ ! -f "$BIN_PATH" ]]; then
  echo "ERROR: release binary not found at $BIN_PATH" >&2
  exit 1
fi

rm -rf "$APP_BUNDLE" "$STAGING_DIR" "$DMG_PATH" "$DMG_PATH.sha256"
mkdir -p "$APP_BUNDLE/Contents/MacOS" "$APP_BUNDLE/Contents/Resources"

cp "$BIN_PATH" "$APP_BUNDLE/Contents/MacOS/database-studio"
chmod 0755 "$APP_BUNDLE/Contents/MacOS/database-studio"
cp "$INFO_PLIST" "$APP_BUNDLE/Contents/Info.plist"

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
hdiutil create -volname "Database Studio" -srcfolder "$STAGING_DIR" -ov -format UDZO "$DMG_PATH" >/dev/null
rm -rf "$STAGING_DIR"

if [[ -n "${DEVELOPER_ID_APP:-}" && -n "${NOTARY_KEYCHAIN_PROFILE:-}" ]]; then
  echo "==> Signing & notarising DMG..."
  codesign --force --timestamp --sign "$DEVELOPER_ID_APP" "$DMG_PATH"
  xcrun notarytool submit "$DMG_PATH" --keychain-profile "$NOTARY_KEYCHAIN_PROFILE" --wait
  xcrun stapler staple "$DMG_PATH"
  spctl --assess --type open --context context:primary-signature -v "$DMG_PATH"
fi

# Run from the DMG's folder so the checksum file names the DMG only, never a local path,
# and `shasum -a 256 -c` works next to the downloaded file.
echo "==> Computing SHA-256 checksums..."
(cd "$DIST_DIR" && shasum -a 256 "$DMG_NAME" > "$DMG_NAME.sha256")

echo "==> Bundle size report:"
du -sh "$APP_BUNDLE" "$DMG_PATH"
cat "$DMG_PATH.sha256"
