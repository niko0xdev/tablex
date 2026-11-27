#!/usr/bin/env bash
set -euo pipefail

# Builds Database Studio.app (ARM64 release) and optionally signs, notarizes, and creates a DMG.
# Governance rule: `design-gallery` and test fixtures are NEVER included in the `.app` bundle.

ROOT_DIR="$(cd "$(dirname "$0")/../.." && pwd)"
DIST_DIR="$ROOT_DIR/dist"
APP_NAME="Database Studio.app"
APP_BUNDLE="$DIST_DIR/$APP_NAME"
DMG_PATH="$DIST_DIR/Database-Studio-arm64.dmg"

echo "==> Building locked release binary (database-studio only; excluding design-gallery)..."
cargo build --release --locked --package database-studio --bin database-studio --target aarch64-apple-darwin

BIN_PATH="$ROOT_DIR/target/aarch64-apple-darwin/release/database-studio"
if [[ ! -f "$BIN_PATH" ]]; then
  echo "ERROR: release binary not found at $BIN_PATH" >&2
  exit 1
fi

rm -rf "$APP_BUNDLE" "$DMG_PATH"
mkdir -p "$APP_BUNDLE/Contents/MacOS" "$APP_BUNDLE/Contents/Resources"

cp "$BIN_PATH" "$APP_BUNDLE/Contents/MacOS/database-studio"
chmod 0755 "$APP_BUNDLE/Contents/MacOS/database-studio"
cp "$ROOT_DIR/packaging/macos/Info.plist" "$APP_BUNDLE/Contents/Info.plist"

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

echo "==> Creating compressed DMG..."
hdiutil create -volname "Database Studio" -srcfolder "$APP_BUNDLE" -ov -format UDZO "$DMG_PATH" >/dev/null

if [[ -n "${DEVELOPER_ID_APP:-}" && -n "${NOTARY_KEYCHAIN_PROFILE:-}" ]]; then
  echo "==> Signing & notarizing DMG..."
  codesign --force --timestamp --sign "$DEVELOPER_ID_APP" "$DMG_PATH"
  xcrun notarytool submit "$DMG_PATH" --keychain-profile "$NOTARY_KEYCHAIN_PROFILE" --wait
  xcrun stapler staple "$DMG_PATH"
  spctl --assess --type open --context context:primary-signature -v "$DMG_PATH"
fi

echo "==> Computing SHA-256 checksums..."
shasum -a 256 "$DMG_PATH" > "$DMG_PATH.sha256"

echo "==> Bundle size report:"
du -sh "$APP_BUNDLE" "$DMG_PATH"
cat "$DMG_PATH.sha256"
