#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP_DIR="$ROOT/apps/merch-apple"
BUNDLE_ID="fun.yunle.saier.merch.ios"

# Find a booted iPhone/iPad simulator UDID.
SIM_UDID="$(xcrun simctl list devices booted -j | python3 -c '
import json, sys
data = json.load(sys.stdin)
for _, devs in data.get("devices", {}).items():
    for d in devs:
        if d.get("state") == "Booted" and "iPhone" in d.get("name", ""):
            print(d["udid"])
            sys.exit(0)
for _, devs in data.get("devices", {}).items():
    for d in devs:
        if d.get("state") == "Booted":
            print(d["udid"])
            sys.exit(0)
' || true)"

if [[ -z "$SIM_UDID" ]]; then
  echo "Error: no booted iOS simulator found. Boot one in Simulator.app or run: xcrun simctl boot <UDID>" >&2
  exit 1
fi

echo "==> Target simulator: $SIM_UDID"
bash "$ROOT/scripts/build-merch-apple-xcframework.sh" --sim-only

echo "==> Generating Xcode project via xcodegen"
(cd "$APP_DIR" && xcodegen generate --spec project.yml)

echo "==> Building SaierMerchIOS for simulator"
DERIVED="$ROOT/target/ios-sim-derived"
xcodebuild \
  -project "$APP_DIR/SaierMerch.xcodeproj" \
  -scheme SaierMerchIOS \
  -sdk iphonesimulator \
  -destination "id=$SIM_UDID" \
  -derivedDataPath "$DERIVED" \
  -configuration Debug \
  CODE_SIGNING_ALLOWED=NO \
  build

BUILT_APP="$DERIVED/Build/Products/Debug-iphonesimulator/SaierMerchIOS.app"
if [[ ! -d "$BUILT_APP" ]]; then
  echo "Error: built .app not found at $BUILT_APP" >&2
  exit 1
fi

echo "==> Installing and launching $BUNDLE_ID"
xcrun simctl install "$SIM_UDID" "$BUILT_APP"
xcrun simctl launch "$SIM_UDID" "$BUNDLE_ID"
echo "==> Launched $BUNDLE_ID on simulator $SIM_UDID"
