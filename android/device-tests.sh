#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"

timeout 300 adb wait-for-device shell 'until [ "$(getprop sys.boot_completed)" = 1 ]; do sleep 1; done'
adb shell settings put global animator_duration_scale 1

results=app/build/outputs/androidTest-results/connected
rm -rf "$results"
./gradlew connectedDebugAndroidTest

written=$(grep -rh '@Test' app/src/androidTest | wc -l)
ran=$(grep -rho '<testcase ' "$results" --include='*.xml' | wc -l)
echo "$ran of $written device tests ran"
[ "$ran" -ge "$written" ]
