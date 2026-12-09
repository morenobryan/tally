#!/usr/bin/env bash
# Builds Tally.app (the SwiftUI app in apps/macos/App over the Rust bridge),
# or Tally Dev.app with the dev icon.
#
#   scripts/package.sh            build the stable app into build/
#   scripts/package.sh --dev      build the dev app (graphite + amber icon)
#   scripts/package.sh --install  copy the result into /Applications
#   scripts/package.sh --dev --install
#
# Bundle identifiers stay dev.tally and dev.tally.dev, so the Keychain item
# (service dev.tally, account db-key, read by tally-shell) stays reachable.
# Signing picks, in order: TALLY_SIGN_IDENTITY ("-" forces ad-hoc); a valid
# "Apple Development" identity (free with an Apple ID, from Xcode ▸ Settings ▸
# Accounts ▸ Manage Certificates); "Tally Local Code Signing" (see
# scripts/make-signing-cert.sh); else ad-hoc. Only an Apple identity carries a
# Team ID, and the Keychain keys "Always Allow" for the vault key on it, so
# with one, new builds open the vault without asking. With the others each
# build is a new app to the Keychain: macOS asks again (or stalls) at launch.
#
# A release build opens the real vault unless TALLY_DEV_VAULT_DIR is set. To
# try a bundle safely:
#   TALLY_DEV_VAULT_DIR=$(mktemp -d) TALLY_DEV_HOTKEY=none "build/Tally Dev.app/Contents/MacOS/Tally"
set -euo pipefail
cd "$(dirname "$0")/.."

variant=stable
install=false
for arg in "$@"; do
    case "$arg" in
        --dev) variant=dev ;;
        --install) install=true ;;
        -h | --help)
            sed -n '2,17p' "$0" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        *)
            echo "package: unknown argument: $arg" >&2
            exit 2
            ;;
    esac
done

if [[ $variant == dev ]]; then
    name="Tally Dev"
    bundle_id="dev.tally.dev"
    icon="TallyDev"
else
    name="Tally"
    bundle_id="dev.tally"
    icon="Tally"
fi

version=0.1.0
executable=Tally
package_dir=apps/macos/App
fonts_dir=apps/macos/TallyUI/Sources/TallyUI/Resources/Fonts
# Absolute, because actool resolves relative paths against its own directory.
bundle="$PWD/build/$name.app"

# 1. The Rust bridge (release) and its Swift bindings. The same cargo
#    invocation builds the MCP server (target/release/tally-mcp), shipped
#    beside the app so it always reads the vault version the app writes
#    (point an MCP client at Contents/MacOS/tally-mcp).
scripts/build-ffi.sh

# 2. The Swift app, release.
swift build -c release --package-path "$package_dir"
bin_dir="$(swift build -c release --package-path "$package_dir" --show-bin-path)"

# 3. The bundle skeleton.
rm -rf "$bundle"
mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources/Fonts"
cp "$bin_dir/$executable" "$bundle/Contents/MacOS/$executable"
# SwiftPM leaves the symbol table in a release executable (the Rust symbols
# from libtally_ffi.a included; Cargo's `strip` only covers what Cargo links).
# Strip it as Xcode does for apps; tally-mcp is already stripped by Cargo.
xcrun strip "$bundle/Contents/MacOS/$executable"
cp target/release/tally-mcp "$bundle/Contents/MacOS/tally-mcp"

# SwiftPM resource bundles (TallyUI_TallyUI.bundle, ...) go in
# Contents/Resources: the generated `Bundle.module` accessor looks in
# `Bundle.main.resourceURL` first, and the bundle root must stay sealed for
# code signing.
for resource_bundle in "$bin_dir"/*.bundle; do
    [[ -e $resource_bundle ]] || continue
    ditto "$resource_bundle" "$bundle/Contents/Resources/$(basename "$resource_bundle")"
done

# Fonts load through ATSApplicationFontsPath (relative to Contents/Resources)
# before the first view renders; the app then skips registering them by URL.
cp "$fonts_dir"/*.ttf "$fonts_dir"/*-OFL.txt "$bundle/Contents/Resources/Fonts/"

# 4. The icon: the layered Icon Composer document becomes Assets.car for
#    macOS 26+ and an .icns fallback. The partial plist supplies both keys.
xcrun actool "$PWD/assets/icons/$icon.icon" \
    --compile "$bundle/Contents/Resources" \
    --platform macosx \
    --minimum-deployment-target 14.0 \
    --app-icon "$icon" \
    --output-partial-info-plist "$bundle/Contents/Resources/icon-partial.plist" >/dev/null

# 5. Info.plist. The minimum system follows the Swift packages (macOS 14).
cat > "$bundle/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>$name</string>
    <key>CFBundleDisplayName</key>
    <string>$name</string>
    <key>CFBundleIdentifier</key>
    <string>$bundle_id</string>
    <key>CFBundleExecutable</key>
    <string>$executable</string>
    <key>CFBundleIconFile</key>
    <string>$icon</string>
    <key>CFBundleIconName</key>
    <string>$icon</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>$version</string>
    <key>CFBundleVersion</key>
    <string>1</string>
    <key>LSMinimumSystemVersion</key>
    <string>14.0</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.productivity</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSPrincipalClass</key>
    <string>NSApplication</string>
    <key>ATSApplicationFontsPath</key>
    <string>Fonts</string>
    <key>NSHumanReadableCopyright</key>
    <string>Tally</string>
    <!-- Calendar events on the Day screen (App Core/CalendarSource.swift). -->
    <key>NSCalendarsFullAccessUsageDescription</key>
    <string>Tally shows events from your calendars next to your day's blocks. It never changes them.</string>
    <key>NSCalendarsUsageDescription</key>
    <string>Tally shows events from your calendars next to your day's blocks. It never changes them.</string>
    <key>UTExportedTypeDeclarations</key>
    <array>
        <dict>
            <!-- A dragged task (TallyUI ListDrag.swift, UTType.tallyTask). -->
            <key>UTTypeIdentifier</key>
            <string>dev.tally.task</string>
            <key>UTTypeDescription</key>
            <string>Tally task</string>
            <key>UTTypeConformsTo</key>
            <array>
                <string>public.data</string>
            </array>
        </dict>
        <dict>
            <!-- A dragged section heading (TallyUI ListDrag.swift, UTType.tallySection). -->
            <key>UTTypeIdentifier</key>
            <string>dev.tally.section</string>
            <key>UTTypeDescription</key>
            <string>Tally section</string>
            <key>UTTypeConformsTo</key>
            <array>
                <string>public.data</string>
            </array>
        </dict>
    </array>
</dict>
</plist>
PLIST

rm -f "$bundle/Contents/Resources/icon-partial.plist"
plutil -lint "$bundle/Contents/Info.plist" >/dev/null

# 6. Signing, inside out: nested resource bundles and the MCP server first,
#    then the app.
local_identity="Tally Local Code Signing"
# The first valid Apple Development identity, by its SHA-1 so a second copy of
# the certificate can't make the name ambiguous.
apple_hash=$(security find-identity -v -p codesigning 2>/dev/null \
    | awk '/"Apple Development: / { print $2; exit }')
apple_name=$(security find-identity -v -p codesigning 2>/dev/null \
    | sed -n 's/.*"\(Apple Development: [^"]*\)".*/\1/p' | head -n 1)
if [[ -n ${TALLY_SIGN_IDENTITY:-} ]]; then
    identity=$TALLY_SIGN_IDENTITY
    label=$identity
elif [[ -n $apple_hash ]]; then
    identity=$apple_hash
    label=$apple_name
elif security find-certificate -c "$local_identity" >/dev/null 2>&1; then
    identity=$local_identity
    label=$identity
else
    identity=-
    label=-
fi
for resource_bundle in "$bundle/Contents/Resources"/*.bundle; do
    [[ -e $resource_bundle ]] || continue
    codesign --force --sign "$identity" "$resource_bundle" >/dev/null
done
# Its own identifier, so the Keychain names it when it first asks for the key.
codesign --force --sign "$identity" --identifier dev.tally.mcp \
    "$bundle/Contents/MacOS/tally-mcp" >/dev/null
codesign --force --sign "$identity" "$bundle" >/dev/null
codesign --verify --strict "$bundle"
if [[ $identity == - ]]; then
    echo "signed ad-hoc (an Apple Development certificate stops Keychain prompts on rebuilds)"
else
    echo "signed with \"$label\""
fi

if $install; then
    destination=/Applications
    if [[ ! -w $destination ]]; then
        destination="$HOME/Applications"
        mkdir -p "$destination"
    fi
    rm -rf "$destination/$name.app"
    ditto "$bundle" "$destination/$name.app"
    echo "installed $destination/$name.app"
else
    echo "built $bundle"
fi
