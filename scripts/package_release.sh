#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
APP_NAME="One"
VERSION="0.1.0"
RELEASE_DIR="$ROOT_DIR/releases"
STAGE_APP="$RELEASE_DIR/${APP_NAME}.app"
INSTALL_APP="/Applications/${APP_NAME}.app"
ZIP_PATH="$RELEASE_DIR/${APP_NAME}-${VERSION}-arm64.zip"
ICON_PATH="$ROOT_DIR/assets/One.icns"

export PATH="$HOME/.cargo/bin:$PATH"

cd "$ROOT_DIR"

echo "[1/5] Running unit tests..."
cargo test

echo "[2/5] Generating macOS app icon..."
mkdir -p "$ROOT_DIR/assets" "$RELEASE_DIR"
if [ ! -f "$ICON_PATH" ]; then
    TMP_ICON_DIR="$(mktemp -d)"
    BASE_PNG="$TMP_ICON_DIR/icon_1024.png"
    ICONSET="$TMP_ICON_DIR/One.iconset"
    mkdir -p "$ICONSET"
    swift "$ROOT_DIR/scripts/make_icon.swift" "$BASE_PNG"
    for sz in 16 32 128 256 512; do
        sips -z "$sz" "$sz" "$BASE_PNG" --out "$ICONSET/icon_${sz}x${sz}.png" >/dev/null
        sz2=$((sz * 2))
        sips -z "$sz2" "$sz2" "$BASE_PNG" --out "$ICONSET/icon_${sz}x${sz}@2x.png" >/dev/null
    done
    iconutil -c icns "$ICONSET" -o "$ICON_PATH"
    rm -rf "$TMP_ICON_DIR"
fi

echo "[3/5] Building optimized release binary..."
cargo build --release

echo "[4/5] Assembling standalone ${APP_NAME}.app..."
rm -rf "$STAGE_APP"
mkdir -p "$STAGE_APP/Contents/MacOS" "$STAGE_APP/Contents/Resources"
cp "$ROOT_DIR/target/release/one" "$STAGE_APP/Contents/MacOS/one"
chmod +x "$STAGE_APP/Contents/MacOS/one"
cp "$ICON_PATH" "$STAGE_APP/Contents/Resources/One.icns"

cat > "$STAGE_APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>zh_CN</string>
    <key>CFBundleDisplayName</key>
    <string>${APP_NAME}</string>
    <key>CFBundleExecutable</key>
    <string>one</string>
    <key>CFBundleIconFile</key>
    <string>One</string>
    <key>CFBundleIdentifier</key>
    <string>dev.one.terminal</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>${APP_NAME}</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${VERSION}</string>
    <key>CFBundleVersion</key>
    <string>1</string>
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSAppTransportSecurity</key>
    <dict>
        <key>NSAllowsArbitraryLoads</key>
        <true/>
        <key>NSAllowsArbitraryLoadsInWebContent</key>
        <true/>
    </dict>
    <key>NSPrincipalClass</key>
    <string>NSApplication</string>
</dict>
</plist>
EOF

resolve_sign_identity() {
    if [ -n "${ONE_SIGN_IDENTITY:-}" ]; then
        echo "$ONE_SIGN_IDENTITY"
        return
    fi
    local valid_ids
    valid_ids="$(security find-identity -v -p codesigning 2>/dev/null | grep -v 'CSSMERR_' || true)"
    local picked
    picked="$(printf '%s\n' "$valid_ids" | awk '/Developer ID Application/ { print $2; exit }')"
    if [ -z "$picked" ]; then
        picked="$(printf '%s\n' "$valid_ids" | awk '/Apple Development/ { print $2; exit }')"
    fi
    echo "${picked:--}"
}

SIGN_IDENTITY="$(resolve_sign_identity)"
if [ "$SIGN_IDENTITY" = "-" ]; then
    echo "Signing with ad-hoc identity (-)..."
    codesign --force --deep --sign - "$STAGE_APP"
else
    echo "Signing with stable certificate ($SIGN_IDENTITY)..."
    codesign --force --deep --sign "$SIGN_IDENTITY" "$STAGE_APP"
fi

echo "[5/5] Installing to ${INSTALL_APP} and creating ${ZIP_PATH}..."
rm -rf "$INSTALL_APP"
ditto "$STAGE_APP" "$INSTALL_APP"
rm -f "$ZIP_PATH"
ditto -c -k --sequesterRsrc --keepParent "$STAGE_APP" "$ZIP_PATH"

echo "RELEASE_DONE"
echo "INSTALLED_APP=$INSTALL_APP"
echo "ARCHIVE_ZIP=$ZIP_PATH"
ls -lh "$INSTALL_APP/Contents/MacOS/one" "$ZIP_PATH"
