#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"

part=${1:-1}
parts=${2:-1}
apks=app/build/outputs/apk
results=app/build/outputs/device-tests.txt
runner=app.syzygy.test/androidx.test.runner.AndroidJUnitRunner

[ "$parts" -gt 1 ] || ./gradlew assembleDebug assembleDebugAndroidTest

timeout 300 adb wait-for-device shell 'until [ "$(getprop sys.boot_completed)" = 1 ] && pm path android > /dev/null 2>&1; do sleep 1; done'
adb install -r -g "$apks/debug/app-debug.apk"
adb install -r -g "$apks/androidTest/debug/app-debug-androidTest.apk"
adb shell settings put global animator_duration_scale 1
adb shell am broadcast -a android.intent.action.CLOSE_SYSTEM_DIALOGS

tests=$(adb shell am instrument -w -r -e log true "$runner" | tr -d '\r' |
    awk -F= '/ class=/ { class = $2 } / test=/ { print class "#" $2 }' | sort -u)
written=$(grep -rh '@Test' app/src/androidTest | wc -l)
found=$(wc -l <<< "$tests")
echo "$found of $written device tests found"
[ "$found" -ge "$written" ]

chosen=$(awk -v part="$part" -v parts="$parts" 'NR % parts == part % parts' <<< "$tests")
echo "running $(wc -l <<< "$chosen") of them, part $part of $parts"
adb shell am instrument -w -e class "$(paste -sd, <<< "$chosen")" "$runner" | tee "$results"
grep -q "^OK ($(wc -l <<< "$chosen") tests)" "$results"
