#!/usr/bin/env bash
set -euo pipefail

if [[ $# -lt 2 || ! -f $1 ]]; then
    echo "usage: $0 <apk> <vulkan|gles|auto> [runs=10]" >&2
    exit 2
fi

apk=$1
backend=$2
runs=${3:-10}
adb=${ANDROID_HOME:-$HOME/Android/Sdk}/platform-tools/adb
package=app.syzygy

to_ms() {
    if [[ $1 =~ \+(([0-9]+)s)?([0-9]+)ms ]]; then
        echo $(( ${BASH_REMATCH[2]:-0} * 1000 + 10#${BASH_REMATCH[3]} ))
    else
        echo "no 'Fully drawn' time in: $1" >&2
        return 1
    fi
}

"$adb" install -r "$apk" >/dev/null

startup_ms=()
for _ in $(seq "$runs"); do
    "$adb" shell am force-stop "$package"
    "$adb" logcat -c
    "$adb" shell am start -W -n "$package/.MainActivity" --es backend "$backend" >/dev/null
    line=$(timeout 15 "$adb" logcat -m 1 -e "Fully drawn $package")
    startup_ms+=("$(to_ms "$line")")
done

sorted=$(printf '%s\n' "${startup_ms[@]}" | sort -n)
median=$(awk '{v[NR]=$1} END {print (NR % 2 ? v[(NR+1)/2] : (v[NR/2] + v[NR/2+1]) / 2)}' <<<"$sorted")
max=$(tail -n 1 <<<"$sorted")
read -r pss_kb rss_kb < <("$adb" shell dumpsys meminfo "$package" | awk '/TOTAL PSS:/ {print $3, $6}')
so_raw=$(unzip -p "$apk" lib/arm64-v8a/libsyzygy.so | wc -c)
so_gzip=$(unzip -p "$apk" lib/arm64-v8a/libsyzygy.so | gzip -9 | wc -c)
apk_bytes=$(stat -c %s "$apk")

echo "backend:           $backend"
echo "cold start ms:     ${startup_ms[*]}"
echo "cold start median: ${median} ms, max ${max} ms (n=$runs)"
echo "total PSS / RSS:   $(( pss_kb / 1024 )) MB / $(( rss_kb / 1024 )) MB"
echo "arm64 .so:         $(( so_raw / 1024 )) KB raw, $(( so_gzip / 1024 )) KB gzip -9"
packs=$(unzip -Z1 "$apk" 'assets/*.syzp' | sed 's|assets/||; s|\.syzp||')
for pack in $packs; do
    pack_raw=$(unzip -p "$apk" "assets/$pack.syzp" | wc -c)
    pack_gzip=$(unzip -p "$apk" "assets/$pack.syzp" | gzip -9 | wc -c)
    printf '%-18s %s KB raw, %s KB gzip -9\n' "$pack pack:" "$(( pack_raw / 1024 ))" "$(( pack_gzip / 1024 ))"
done
echo "APK:               $(( apk_bytes / 1024 )) KB"
