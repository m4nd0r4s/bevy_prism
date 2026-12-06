#!/usr/bin/env bash
# Records seamless video loops of examples for the website (prism-cdw.2).
#
#   scripts/record.sh physarum galaxy erosion          # build (release), record, encode
#   scripts/record.sh --secs 6 --size 1280x720 grass   # a shorter, smaller one
#   scripts/record.sh --website water                  # also copy into website/public/media/
#   scripts/record.sh --encode-only --keep-frames fluid  # re-encode frames that are already there
#
# For each example it runs the release binary with PRISM_RECORD (fixed 1/60 s step, every frame of
# the capture camera as target/record/<example>/frame_NNNNN.png; the example's `RecordPreset`
# sets the loop length, the warm-up, the camera path and the cross-fade, see
# `bevy_prism::example::record`), then encodes with ffmpeg:
#
#   docs/media/<example>/loop.webm    VP9, yuv420p
#   docs/media/<example>/loop.mp4     H.264, yuv420p, +faststart
#   docs/media/<example>/poster.jpg   a frame from the middle of the loop
#
# The loop closes without a cut: the recorder saves `xfade` extra seconds, and the encoder blends
# that tail into the head (frame N+i fades into frame i, smoothstep), so the last frame is followed
# by the first. With `xfade = 0` in the preset the content already loops (periodic camera and
# simulation) and nothing is blended. The PNG frames are deleted after the encode.
#
# Size: each file is held to --max-mb (4 MB by default): the encoders run in constrained-quality
# mode (CRF with a bitrate cap derived from the budget) and the cap is lowered and the encode
# repeated (with a higher CRF) if the file still comes out bigger. If it takes more than 4 tries, a 1280x720 variant
# (loop-720.webm/.mp4) is written as well.
#
# Only with --website does the script write outside the repo's own folders: it copies the three
# files to website/public/media/<example>/<example>.{webm,mp4,jpg}, the names prismData.ts expects.
set -euo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
FFMPEG=${FFMPEG:-/opt/homebrew/bin/ffmpeg}
[ -x "$FFMPEG" ] || FFMPEG=$(command -v ffmpeg)

SECS=0
SIZE=""
OUTFPS=60
MAX_MB=4
POSTER_AT=""
KEEP=0
BUILD=1
RUN=1
WEBSITE=0
FEATURES=""
CRF_VP9=32
CRF_X264=22
EXAMPLES=()

usage() { sed -n '2,/^set -euo/p' "$0" | sed '$d' | sed 's/^# \{0,1\}//'; }

while [ $# -gt 0 ]; do
  case $1 in
    --secs) SECS=$2; shift 2;;
    --size) SIZE=$2; shift 2;;
    --fps) OUTFPS=$2; shift 2;;
    --max-mb) MAX_MB=$2; shift 2;;
    --poster-at) POSTER_AT=$2; shift 2;;
    --crf-vp9) CRF_VP9=$2; shift 2;;
    --crf-x264) CRF_X264=$2; shift 2;;
    --features) FEATURES=$2; shift 2;;
    --keep-frames) KEEP=1; shift;;
    --no-build) BUILD=0; shift;;
    --encode-only) BUILD=0; RUN=0; shift;;
    --website) WEBSITE=1; shift;;
    -h|--help) usage; exit 0;;
    -*) echo "unknown option $1" >&2; exit 2;;
    *) EXAMPLES+=("$1"); shift;;
  esac
done
[ ${#EXAMPLES[@]} -gt 0 ] || { usage; exit 2; }

file_size() { stat -f %z "$1" 2> /dev/null || stat -c %s "$1"; }

# encode <frames dir> <out dir> <extra scale filter or ''> <suffix ('' or -720)>
encode() {
  local dir=$1 out=$2 scale=$3 sfx=$4
  # shellcheck disable=SC1091
  . "$dir/record.env"
  local n=$LOOP_FRAMES k=$XFADE_FRAMES
  local secs_out limit_bytes cap_kbps
  secs_out=$(awk -v n="$n" -v f="$FPS" 'BEGIN { printf "%.4f", n / f }')
  limit_bytes=$(awk -v m="$MAX_MB" 'BEGIN { printf "%d", m * 1000000 }')
  # The cap starts at ~95% of the budget (container overhead) and drops 15% per retry.
  cap_kbps=$(awk -v b="$limit_bytes" -v s="$secs_out" 'BEGIN { printf "%d", b * 8 / 1000 / s * 0.95 }')
  # The filter graph: blend the tail into the head, then the body; fps and format last.
  local chain post
  post="fps=$OUTFPS${scale:+,$scale},format=yuv420p"
  if [ "$k" -gt 0 ]; then
    local s="((N+1)/($k+1))"
    local w="($s*$s*(3-2*$s))"
    chain="[0:v]format=gbrp,split=3[a][b][c];\
[a]trim=start_frame=$n:end_frame=$((n + k)),setpts=PTS-STARTPTS[tail];\
[b]trim=start_frame=0:end_frame=$k,setpts=PTS-STARTPTS[head];\
[c]trim=start_frame=$k:end_frame=$n,setpts=PTS-STARTPTS[body];\
[tail][head]blend=all_expr='A*(1-$w)+B*$w'[mix];\
[mix][body]concat=n=2:v=1:a=0,$post[v]"
  else
    chain="[0:v]trim=start_frame=0:end_frame=$n,setpts=PTS-STARTPTS,$post[v]"
  fi
  mkdir -p "$out"
  local webm="$out/loop$sfx.webm" mp4="$out/loop$sfx.mp4" ok=1
  # Each encoder retries alone until the file fits. VP9 is a two-pass constrained-quality encode
  # (CRF with an average-bitrate cap), which holds the size even for noise; x264 is CRF with a
  # higher CRF on each retry.
  local crf=$CRF_VP9 cap=$cap_kbps tries=0 size pass
  while :; do
    for pass in 1 2; do
      if [ $pass -eq 1 ]; then
        "$FFMPEG" -y -loglevel error -framerate "$FPS" -i "$dir/frame_%05d.png" -filter_complex "$chain" -map '[v]' \
          -c:v libvpx-vp9 -crf "$crf" -b:v "${cap}k" -quality good -cpu-used 3 -row-mt 1 -tile-columns 2 \
          -pix_fmt yuv420p -an -pass 1 -passlogfile "$dir/vp9pass" -f null /dev/null
      else
        "$FFMPEG" -y -loglevel error -framerate "$FPS" -i "$dir/frame_%05d.png" -filter_complex "$chain" -map '[v]' \
          -c:v libvpx-vp9 -crf "$crf" -b:v "${cap}k" -quality good -cpu-used 2 -row-mt 1 -tile-columns 2 \
          -pix_fmt yuv420p -an -pass 2 -passlogfile "$dir/vp9pass" "$webm"
      fi
    done
    size=$(file_size "$webm")
    [ "$size" -le "$limit_bytes" ] && break
    tries=$((tries + 1))
    if [ $tries -ge 4 ]; then ok=0; break; fi
    cap=$((cap * 85 / 100))
    echo "  webm $size bytes is over budget: retrying with a cap of ${cap} kbps"
  done
  crf=$CRF_X264 cap=$cap_kbps tries=0
  while :; do
    "$FFMPEG" -y -loglevel error -framerate "$FPS" -i "$dir/frame_%05d.png" -filter_complex "$chain" -map '[v]' \
      -c:v libx264 -crf "$crf" -maxrate "${cap}k" -bufsize "${cap}k" -preset medium \
      -pix_fmt yuv420p -movflags +faststart -an "$mp4"
    size=$(file_size "$mp4")
    [ "$size" -le "$limit_bytes" ] && break
    tries=$((tries + 1))
    if [ $tries -ge 4 ]; then ok=0; break; fi
    crf=$((crf + 4)); cap=$((cap * 85 / 100))
    echo "  mp4 $size bytes is over budget: retrying with crf $crf, cap ${cap} kbps"
  done
  [ $ok -eq 1 ] || echo "  warning: still over $MAX_MB MB after 4 tries" >&2
  [ $ok -eq 1 ]
}

for ex in "${EXAMPLES[@]}"; do
  echo "== $ex"
  frames="$ROOT/target/record/$ex"
  out="$ROOT/docs/media/$ex"
  if [ $BUILD -eq 1 ]; then
    (cd "$ROOT" && CARGO_INCREMENTAL=0 cargo build --release -p bevy_prism --example "$ex" ${FEATURES:+--features "$FEATURES"})
  fi
  if [ $RUN -eq 1 ]; then
    rm -rf "$frames"
    (cd "$ROOT" && BEVY_ASSET_ROOT=crates/bevy_prism PRISM_NO_VSYNC=1 PRISM_RECORD="$SECS" \
      PRISM_RECORD_DIR="$frames" ${SIZE:+PRISM_RECORD_SIZE="$SIZE"} \
      "target/release/examples/$ex" 2>&1 | grep -E "^(record|FAIL|PASS)|panicked|ERROR" || true)
  fi
  [ -f "$frames/record.env" ] || { echo "no $frames/record.env: the recording did not finish" >&2; exit 1; }
  # shellcheck disable=SC1091
  . "$frames/record.env"
  start=$(awk -v k="$XFADE_FRAMES" -v n="$LOOP_FRAMES" -v p="${POSTER_AT:-${POSTER:-0.45}}" 'BEGIN { printf "%d", k + (n - k) * p }')
  mkdir -p "$out"
  "$FFMPEG" -y -loglevel error -start_number "$start" -framerate "$FPS" -i "$frames/frame_%05d.png" -frames:v 1 \
    -vf "scale='min(1600,iw)':-2" -q:v 3 "$out/poster.jpg"
  if encode "$frames" "$out" "" ""; then :; elif [ "$HEIGHT" -gt 720 ]; then
    echo "  writing a 720p variant"
    encode "$frames" "$out" "scale=-2:720" "-720" || true
  fi
  printf '  %s: webm %s KB, mp4 %s KB, poster %s KB\n' "$ex" "$(($(file_size "$out/loop.webm") / 1000))" \
    "$(($(file_size "$out/loop.mp4") / 1000))" "$(($(file_size "$out/poster.jpg") / 1000))"
  if [ $WEBSITE -eq 1 ]; then
    dest="$ROOT/website/public/media/$ex"
    mkdir -p "$dest"
    cp -f "$out/loop.webm" "$dest/$ex.webm"
    cp -f "$out/loop.mp4" "$dest/$ex.mp4"
    cp -f "$out/poster.jpg" "$dest/$ex.jpg"
    echo "  copied to website/public/media/$ex/"
  fi
  [ $KEEP -eq 1 ] || rm -rf "$frames"
done
