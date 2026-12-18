#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
APP_NAME="One Dev"
APP_BUNDLE="$ROOT_DIR/dist/One-Dev.app"
CONTENTS="$APP_BUNDLE/Contents"
MACOS_DIR="$CONTENTS/MacOS"
RESOURCES_DIR="$CONTENTS/Resources"
ICON_PATH="$ROOT_DIR/assets/One.icns"

export PATH="$HOME/.cargo/bin:$PATH"

echo "Building ${APP_NAME} (dev release bundle, isolated from /Applications/One.app)..."
cd "$ROOT_DIR"
cargo build --release

echo "Creating ${APP_BUNDLE}..."
rm -rf "$APP_BUNDLE"
mkdir -p "$MACOS_DIR" "$RESOURCES_DIR"

cp "$ROOT_DIR/target/release/one" "$MACOS_DIR/one-bin"
chmod +x "$MACOS_DIR/one-bin"

# Wrapper isolates dev workspace data into ~/Library/Application Support/One-Dev
cat > "$MACOS_DIR/one-dev" <<'WRAP'
#!/usr/bin/env bash
export ONE_DATA_DIR="$HOME/Library/Application Support/One-Dev"
exec "$(dirname "$0")/one-bin" "$@"
WRAP
chmod +x "$MACOS_DIR/one-dev"

if [ -f "$ICON_PATH" ]; then
    cp "$ICON_PATH" "$RESOURCES_DIR/One.icns"
fi

cat > "$CONTENTS/Info.plist" <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>zh_CN</string>
    <key>CFBundleDisplayName</key>
    <string>One Dev</string>
    <key>CFBundleExecutable</key>
    <string>one-dev</string>
    <key>CFBundleIconFile</key>
    <string>One</string>
    <key>CFBundleIdentifier</key>
    <string>dev.one.terminal.dev</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>One Dev</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>0.1.0-dev</string>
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
    codesign --force --deep --sign - "$APP_BUNDLE" >/dev/null 2>&1 || true
else
    echo "Signing dev bundle with stable certificate ($SIGN_IDENTITY)..."
    codesign --force --deep --sign "$SIGN_IDENTITY" "$APP_BUNDLE" || codesign --force --deep --sign - "$APP_BUNDLE" >/dev/null 2>&1 || true
fi

echo "Done! Dev bundle created at: $APP_BUNDLE"
echo "Run with: open \"$APP_BUNDLE\""
