#!/usr/bin/env bash
set -euo pipefail

if [[ $# -lt 2 || ! -f $1 || ! $2 =~ ^(vulkan|gles)$ ]]; then
    echo "usage: $0 <apk> <vulkan|gles> [swipes=10] [settle_s=3] [pause_ms=100] [idle_s=60]" >&2
    exit 2
fi

apk=$1
backend=$2
swipes=${3:-10}
settle_s=${4:-3}
pause_ms=${5:-100}
idle_s=${6:-60}
adb=${ANDROID_HOME:-$HOME/Android/Sdk}/platform-tools/adb
package=app.syzygy

sf() {
    "$adb" shell dumpsys SurfaceFlinger "$@" | tr -d '\r'
}

sky_frame_counter() {
    sf | awk '/Layer \[[0-9]+\]/ {want = /SurfaceView\[app.syzygy.*\(BLAST\)/; next} want && !n && match($0, /frame=[0-9]+/) {print substr($0, RSTART + 6, RLENGTH - 6); want = 0; n = 1}'
}

"$adb" install -r "$apk" >/dev/null
"$adb" shell am force-stop "$package"
"$adb" shell am start -W -n "$package/.MainActivity" --es backend "$backend" >/dev/null
sleep 2

if [[ -z $(sky_frame_counter) ]]; then
    echo "no SurfaceView[$package layer in 'dumpsys SurfaceFlinger'" >&2
    exit 1
fi

read -r width height < <("$adb" shell wm size | awk '{split($NF, s, "x"); print s[1], s[2]}')
left=$(( width / 5 ))
right=$(( width * 4 / 5 ))
y=$(( height / 2 ))

trap 'sf --timestats -disable >/dev/null' EXIT
sf --timestats -clear -enable >/dev/null
for i in $(seq "$swipes"); do
    if (( i % 2 )); then
        "$adb" shell input swipe "$left" "$y" "$right" "$y" 400
    else
        "$adb" shell input swipe "$right" "$y" "$left" "$y" 400
    fi
done

refresh_ns=$(sf --latency | head -n 1)
sf --timestats -dump | awk -v refresh="$refresh_ns" -v backend="$backend" -v pause="$pause_ms" '
    /^layerName = / {sky = index($0, "SurfaceView[app.syzygy") > 0}
    /^totalFrames = / {frames = $3}
    /^present2present histogram/ && sky {getline; if (frames >= best) {best = frames; hist = $0}}
    END {
        n = split(hist, b, " ")
        for (i = 1; i <= n; i++) {
            split(b[i], kv, /ms=/)
            if (kv[1] > pause) paused += kv[2]; else total += kv[2]
        }
        if (total < 1) {print "no presented frames" > "/dev/stderr"; exit 1}
        limit = 1.5 * refresh / 1e6
        for (i = 1; i <= n; i++) {
            split(b[i], kv, /ms=/)
            if (kv[1] > pause) continue
            cum += kv[2]
            if (!med && cum >= total / 2) med = kv[1]
            if (!p95 && cum >= 0.95 * total) p95 = kv[1]
            if (kv[1] >= limit) late += kv[2]
        }
        printf "backend:           %s\n", backend
        printf "refresh period:    %.2f ms\n", refresh / 1e6
        printf "intervals:         %d\n", total
        printf "totalFrames:       %d\n", best
        printf "interval median:   %d ms\n", med
        printf "interval p95:      %d ms\n", p95
        printf "dropped (> 1.5x):  %.1f %%\n", 100 * late / total
        printf "pauses excluded:   %d (> %d ms)\n", paused, pause
    }'
sleep "$settle_s"
before=$(sky_frame_counter)
sleep "$idle_s"
after=$(sky_frame_counter)
echo "idle frames in $idle_s s: $(( after - before ))"
