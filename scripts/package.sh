#!/usr/bin/env bash
# Builds Tally.app, or Tally Dev.app with the dev icon.
#
#   scripts/package.sh            build the stable app into build/
#   scripts/package.sh --dev      build the dev app (graphite + amber icon)
#   scripts/package.sh --install  copy the result into /Applications
#   scripts/package.sh --dev --install
#
# The bundle is ad-hoc signed. Reinstalling a new build changes its signature,
# so macOS may ask once for keychain access to the Tally vault key.
set -euo pipefail
cd "$(dirname "$0")/.."

variant=stable
install=false
for arg in "$@"; do
    case "$arg" in
        --dev) variant=dev ;;
        --install) install=true ;;
        -h | --help)
            sed -n '2,9p' "$0" | sed 's/^# \{0,1\}//'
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
bundle="build/$name.app"

cargo build --release --locked -p tally-app

rm -rf "$bundle"
mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
cp target/release/tally-app "$bundle/Contents/MacOS/tally-app"

# Compile the layered Icon Composer document into Assets.car for macOS 26+ and
# an .icns fallback for older systems. The partial plist supplies both keys.
xcrun actool "assets/icons/$icon.icon" \
    --compile "$bundle/Contents/Resources" \
    --platform macosx \
    --minimum-deployment-target 13.0 \
    --app-icon "$icon" \
    --output-partial-info-plist "$bundle/Contents/Resources/icon-partial.plist"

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
    <string>tally-app</string>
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
    <string>13.0</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.productivity</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSHumanReadableCopyright</key>
    <string>Tally</string>
</dict>
</plist>
PLIST

rm -f "$bundle/Contents/Resources/icon-partial.plist"

codesign --force --sign - "$bundle" >/dev/null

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
