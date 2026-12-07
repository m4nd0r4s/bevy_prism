#!/usr/bin/env bash
# Records seamless video loops of examples for the website (prism-cdw.2, faster encodes prism-cdw.14).
#
#   scripts/record.sh physarum galaxy erosion          # build (release), record, encode
#   scripts/record.sh --secs 6 --size 1280x720 grass   # a shorter, smaller one
#   scripts/record.sh --fast grass                     # a quicker encode (a little less efficient)
#   scripts/record.sh --website water                  # also copy into website/public/media/
#   scripts/record.sh --encode-only --keep-frames fluid  # re-encode frames that are already there
#
# For each example it runs the release binary with PRISM_RECORD (fixed 1/60 s step, every frame of
# the capture camera as target/record/<example>/frame_NNNNN.png; the example's `RecordPreset`
# sets the loop length, the warm-up, the camera path, the cross-fade and the encoded frame rate,
# see `bevy_prism::example::record`), then encodes with ffmpeg:
#
#   docs/media/<example>/loop.webm    VP9 (or AV1 with --codec av1), yuv420p
#   docs/media/<example>/loop.mp4     H.264, yuv420p, +faststart
#   docs/media/<example>/poster.jpg   a frame from the middle of the loop
#
# The loop closes without a cut: the recorder saves `xfade` extra seconds, and the encoder blends
# that tail into the head (frame N+i fades into frame i, smoothstep), so the last frame is followed
# by the first. With `xfade = 0` in the preset the content already loops (periodic camera and
# simulation) and nothing is blended. The PNG frames are deleted after the encode.
#
# How it encodes (prism-cdw.14): the PNGs are decoded, cross-faded, scaled and converted ONCE into a
# lossless y4m intermediate that every encode (and every retry) reads, so a retry does not pay for
# the PNG decode and the blend again; the VP9 first pass runs once and its statistics are reused by
# every second pass (a retry is one pass, not two); and the WebM and the MP4 are encoded at the same
# time (`--serial` turns that off). `--fast` picks the quick encoder settings (VP9 cpu-used 5/4,
# x264 veryfast); a preset can ask for 30 fps with `RecordPreset::out_fps(30)` (`--out-fps N`
# overrides it), which halves the work and the bytes of a noisy loop.
#
# Size: each file is held to --max-mb (4 MB by default). VP9 is a constrained-quality encode (CRF
# with an average-bitrate cap derived from the budget); H.264 is CRF under a VBV cap. If a file
# comes out bigger the cap is lowered in proportion to the overshoot and the CRF raised, and only the
# second pass (or the x264 run) repeats. After 4 tries a 1280x720 variant (loop-720.webm/.mp4) is written as well.
#
# Only with --website does the script write outside the repo's own folders: it copies the three
# files to website/public/media/<example>/<example>.{webm,mp4,jpg}, the names prismData.ts expects.
set -euo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
FFMPEG=${FFMPEG:-/opt/homebrew/bin/ffmpeg}
[ -x "$FFMPEG" ] || FFMPEG=$(command -v ffmpeg)

SECS=0
SIZE=""
OUTFPS=""
MAX_MB=4
FAST=0
SERIAL=0
CODEC=vp9
THREADS=$(sysctl -n hw.ncpu 2> /dev/null || nproc 2> /dev/null || echo 8)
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
    --fps|--out-fps) OUTFPS=$2; shift 2;;
    --fast) FAST=1; shift;;
    --serial) SERIAL=1; shift;;
    --codec) CODEC=$2; shift 2;;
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
  local out_fps=${OUTFPS:-${OUT_FPS:-$FPS}}
  local secs_out limit_bytes cap_kbps
  secs_out=$(awk -v n="$n" -v f="$FPS" 'BEGIN { printf "%.4f", n / f }')
  limit_bytes=$(awk -v m="$MAX_MB" 'BEGIN { printf "%d", m * 1000000 }')
  # The cap starts at ~92% of the budget (container overhead, the VBV start-up) and drops 15% per retry.
  cap_kbps=$(awk -v b="$limit_bytes" -v s="$secs_out" 'BEGIN { printf "%d", b * 8 / 1000 / s * 0.92 }')
  # The filter graph: blend the tail into the head, then the body; fps and format last.
  local chain post
  post="fps=$out_fps${scale:+,$scale},format=yuv420p"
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
  local webm="$out/loop$sfx.webm" mp4="$out/loop$sfx.mp4"
  # One lossless intermediate for every encode and retry.
  local y4m="$dir/loop$sfx.y4m"
  "$FFMPEG" -y -loglevel error -framerate "$FPS" -i "$dir/frame_%05d.png" -filter_complex "$chain" -map '[v]' \
    -pix_fmt yuv420p -f yuv4mpegpipe "$y4m"
  # (the first pass is slower at cpu-used 5 than at 4: it stays at 4)
  local vp9_cpu1=4 vp9_cpu2=4 x264_preset=medium
  if [ $FAST -eq 1 ]; then vp9_cpu2=5 x264_preset=veryfast; fi
  local threads_vp9=$THREADS threads_x264=0

  # --- WebM: VP9 (or AV1) with a cap. The first pass runs once; a retry is only a second pass.
  encode_webm() {
    # At cpu-used >= 3 libvpx overshoots its cap by 10-25% on noisy frames, so the first cap (72% of the budget) is
    # lower than the budget: a first try that fits costs less than a good guess plus a retry.
    local crf=$CRF_VP9 cap=$((cap_kbps * 72 / 92)) tries=0 size
    if [ "$CODEC" = av1 ]; then
      # SVT-AV1 in constrained-quality (crf + a max rate), one pass: no stats to share.
      local av1_preset=8; [ $FAST -eq 1 ] && av1_preset=10
      crf=${CRF_AV1:-36}
      while :; do
        "$FFMPEG" -y -loglevel error -i "$y4m" -c:v libsvtav1 -preset "$av1_preset" -crf "$crf" \
          -svtav1-params "mbr=$cap" -g 600 -pix_fmt yuv420p -an "$webm"
        size=$(file_size "$webm")
        [ "$size" -le "$limit_bytes" ] && return 0
        tries=$((tries + 1)); [ $tries -ge 4 ] && return 1
        crf=$((crf + 4)); cap=$((cap * 85 / 100))
        echo "  webm $size bytes is over budget: retrying with crf $crf, cap ${cap} kbps"
      done
    fi
    local vp9=(-c:v libvpx-vp9 -row-mt 1 -tile-columns 2 -threads "$threads_vp9" -quality good
      -pix_fmt yuv420p -an -passlogfile "$dir/vp9pass$sfx")
    "$FFMPEG" -y -loglevel error -i "$y4m" "${vp9[@]}" -crf "$crf" -b:v "${cap}k" -cpu-used "$vp9_cpu1" \
      -pass 1 -f null /dev/null
    while :; do
      "$FFMPEG" -y -loglevel error -i "$y4m" "${vp9[@]}" -crf "$crf" -b:v "${cap}k" -cpu-used "$vp9_cpu2" \
        -pass 2 "$webm"
      size=$(file_size "$webm")
      [ "$size" -le "$limit_bytes" ] && return 0
      tries=$((tries + 1)); [ $tries -ge 4 ] && return 1
      # The size follows the cap roughly proportionally: aim 4% under the budget instead of
      # stepping down blindly (one retry is usually enough).
      cap=$((cap * limit_bytes * 94 / 100 / size))
      # The cap alone does not bind on very noisy frames (the quality floor of CRF mode wins): a
      # higher CRF on each retry does.
      crf=$((crf + 3))
      echo "  webm $size bytes is over budget: retrying with crf $crf and a cap of ${cap} kbps"
    done
  }

  # --- MP4: H.264, CRF under a VBV cap (a tighter buffer than the cap, so the file fits at once).
  encode_mp4() {
    local crf=$CRF_X264 cap=$cap_kbps tries=0 size
    while :; do
      "$FFMPEG" -y -loglevel error -i "$y4m" -c:v libx264 -crf "$crf" -maxrate "${cap}k" -bufsize "$((cap / 2))k" \
        -preset "$x264_preset" -threads "$threads_x264" -pix_fmt yuv420p -movflags +faststart -an "$mp4"
      size=$(file_size "$mp4")
      [ "$size" -le "$limit_bytes" ] && return 0
      tries=$((tries + 1)); [ $tries -ge 4 ] && return 1
      crf=$((crf + 3)); cap=$((cap * 85 / 100))
      echo "  mp4 $size bytes is over budget: retrying with crf $crf, cap ${cap} kbps"
    done
  }

  local ok=1 wpid mpid
  if [ $SERIAL -eq 1 ]; then
    encode_webm || ok=0
    encode_mp4 || ok=0
  else
    encode_webm & wpid=$!
    encode_mp4 & mpid=$!
    wait $wpid || ok=0
    wait $mpid || ok=0
  fi
  rm -f "$y4m" "$dir/vp9pass$sfx"*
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
      "${CARGO_TARGET_DIR:-target}/release/examples/$ex" 2>&1 | grep -E "^(record|FAIL|PASS)|panicked|ERROR" || true)
  fi
  [ -f "$frames/record.env" ] || { echo "no $frames/record.env: the recording did not finish" >&2; exit 1; }
  # shellcheck disable=SC1091
  . "$frames/record.env"
  start=$(awk -v k="$XFADE_FRAMES" -v n="$LOOP_FRAMES" -v p="${POSTER_AT:-${POSTER:-0.45}}" 'BEGIN { printf "%d", k + (n - k) * p }')
  mkdir -p "$out"
  "$FFMPEG" -y -loglevel error -start_number "$start" -framerate "$FPS" -i "$frames/frame_%05d.png" -frames:v 1 \
    -vf "scale='min(1600,iw)':-2" -q:v 3 "$out/poster.jpg"
  t_enc=$SECONDS
  if encode "$frames" "$out" "" ""; then :; elif [ "$HEIGHT" -gt 720 ]; then
    echo "  writing a 720p variant"
    encode "$frames" "$out" "scale=-2:720" "-720" || true
  fi
  echo "  encode: $((SECONDS - t_enc)) s"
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
