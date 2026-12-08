#!/usr/bin/env bash
# Prism gate: the whole quality gate in one command (prism-3xc.22).
#
# Per feature config: tests (lib + integration), doctests (none, 2d), clippy -D warnings, rustdoc
# -D warnings (none, inspector, 2d) and the examples under their scripts. Once: rustfmt --check on
# the files changed since a base ref. A disk guard prunes regenerable build output, and a summary
# table closes the run. Exit code: 0 if nothing FAILed (FLAKY and SKIP do not fail), 1 otherwise.
#
# Usage: scripts/gate.sh [--base REF] [--configs LIST|all] [--steps LIST|all] [--tests-only]
#                        [--examples LIST|all] [--no-retry] [--static] [--clean-between]
#                        [--keep-binaries] [--prune-gb N] [--stop-gb N] [--out DIR] [--list]
#
#   --base REF        rustfmt: files changed since REF (default: the latest tag)
#   --configs LIST    comma list of: none debug inspector 2d inspector-2d debug-area debug-2d
#   --steps LIST      comma list of: fmt tests doctests clippy doc examples
#   --tests-only      same as --steps tests
#   --examples LIST   run only these examples (build happens only for them)
#   --no-retry        do not retry the known flaky tests (KNOWN_FLAKY) alone
#   --static          link Bevy statically (default: `bevy/dynamic_linking`: every test and example
#                     executable is ~10 MB instead of ~200 MB, and links in a fraction of the time)
#   --clean-between   delete <target>/debug after every config (the least disk, the most time)
#   --keep-binaries   keep test and example executables after each config (default: delete them)
#   --prune-gb N      free space (GB) below which regenerable output is pruned (default 20)
#   --stop-gb N       free space (GB) below which the gate deletes target/ and stops (default 12)
#   --out DIR         logs and summary (default: $TMPDIR/prism-gate)
#   --list            print the plan and exit
#
# The examples run from the debug build, `BEVY_ASSET_ROOT=crates/bevy_prism` only for them. Exit
# code 77 of an example is a SKIP. `n_body*` (not versioned, it does not compile) is never touched.
# `CARGO_INCREMENTAL=0` is forced: incremental artifacts are the biggest waste of disk here.

set -o pipefail
cd "$(dirname "$0")/.." || exit 2
ROOT=$PWD

# --- configuration ---------------------------------------------------------------------------

ALL_CONFIGS="none debug inspector 2d inspector-2d debug-area debug-2d"
ALL_STEPS="fmt tests doctests clippy doc examples"
DOCTEST_CONFIGS="none 2d"
DOC_CONFIGS="none inspector 2d"
# Examples that are benchmarks: clippy only, never run.
BENCH_EXAMPLES="bench_raw_vs_prism readback_bench std_bench"
# Tests that have been seen failing under machine load; a failure is retried alone once and
# reported as FLAKY if it then passes. Regex over "<cargo rerun args> <test name>".
KNOWN_FLAKY=${GATE_KNOWN_FLAKY:-'prewarm_no_hitch|--test shadow_views|vfx_sub_emitter|fixed_hz_and_fixed'}
# Feature runs of the examples: "config example check(0|1)". The examples without a required
# feature run in config `none`, from the tracked list.
FEATURE_RUNS="
inspector material_lab 0
inspector grass 1
inspector particle_curves 1
inspector vfx_inspector 1
inspector graph_editor 1
inspector graph_basics 1
inspector four_styles 0
2d material2d 0
2d sprite_game 0
2d neon_2d 0
inspector-2d material2d 1
inspector-2d vfx_inspector 1
"
EXAMPLE_TIMEOUT=${GATE_EXAMPLE_TIMEOUT:-900}

BASE=""
CONFIGS="all"
STEPS="all"
EX_FILTER="all"
RETRY=1
DYNAMIC=1
CLEAN_BETWEEN=0
KEEP_BIN=0
PRUNE_GB=20
STOP_GB=12
OUT="${TMPDIR:-/tmp}/prism-gate"
LIST=0

while [ $# -gt 0 ]; do
  case "$1" in
    --base) BASE=$2; shift 2;;
    --configs) CONFIGS=$2; shift 2;;
    --steps) STEPS=$2; shift 2;;
    --tests-only) STEPS=tests; shift;;
    --examples) EX_FILTER=$2; shift 2;;
    --no-retry) RETRY=0; shift;;
    --static) DYNAMIC=0; shift;;
    --clean-between) CLEAN_BETWEEN=1; shift;;
    --keep-binaries) KEEP_BIN=1; shift;;
    --prune-gb) PRUNE_GB=$2; shift 2;;
    --stop-gb) STOP_GB=$2; shift 2;;
    --out) OUT=$2; shift 2;;
    --list) LIST=1; shift;;
    -h|--help) sed -n '2,30p' "$0"; exit 0;;
    *) echo "unknown option: $1 (see --help)" >&2; exit 2;;
  esac
done
[ "$CONFIGS" = all ] && CONFIGS=$ALL_CONFIGS
[ "$STEPS" = all ] && STEPS=$ALL_STEPS
CONFIGS=${CONFIGS//,/ }
STEPS=${STEPS//,/ }
EX_FILTER=${EX_FILTER//,/ }

export CARGO_INCREMENTAL=0
unset BEVY_ASSET_ROOT  # only the examples get it; it breaks prism_asset's own tests
unset RUSTDOCFLAGS

# Config -> `--features` value.
cfg_features() {
  case "$1" in
    none) echo "";;
    debug) echo "bevy_prism/debug";;
    inspector) echo "bevy_prism/inspector";;
    2d) echo "bevy_prism/2d,prism_test/2d";;
    inspector-2d) echo "bevy_prism/inspector,bevy_prism/2d,prism_test/2d";;
    debug-area) echo "bevy_prism/debug,bevy_prism/area_lights";;
    debug-2d) echo "bevy_prism/debug,bevy_prism/2d,prism_test/2d";;
    *) echo "unknown config: $1" >&2; return 1;;
  esac
}
# Does config $1 enable bevy_prism feature $2? (`inspector` implies `debug` and `assets`;
# `assets` is a default feature.)
cfg_has() {
  local f; f=$(cfg_features "$1")
  case "$2" in
    assets) return 0;;
    debug) case ",$f," in *,bevy_prism/debug,*|*,bevy_prism/inspector,*) return 0;; esac;;
    *) case ",$f," in *,bevy_prism/$2,*) return 0;; esac;;
  esac
  return 1
}
in_list() { case " $2 " in *" $1 "*) return 0;; esac; return 1; }

for c in $CONFIGS; do cfg_features "$c" > /dev/null || exit 2; done

# Target dir: always this checkout's own `target/` (prism-3xc.21: two worktrees sharing one
# CARGO_TARGET_DIR overwrite each other's workspace-crate artifacts), and the gate only ever
# deletes inside the repo. `GATE_TARGET_DIR` overrides it (and is never deleted if outside).
if [ -n "${CARGO_TARGET_DIR:-}" ] && [ -z "${GATE_TARGET_DIR:-}" ]; then
  say_early() { printf '%s\n' "$*" >&2; }
  say_early "gate: ignoring CARGO_TARGET_DIR=$CARGO_TARGET_DIR (one target dir per worktree, see AGENTS.md); GATE_TARGET_DIR overrides"
fi
TARGET=${GATE_TARGET_DIR:-$ROOT/target}
case "$TARGET" in /*) ;; *) TARGET=$ROOT/$TARGET;; esac
export CARGO_TARGET_DIR=$TARGET
CAN_DELETE=0
case "$TARGET" in "$ROOT"/*) CAN_DELETE=1;; esac
# Dynamic linking for what gets linked (tests, examples); clippy and rustdoc do not link.
LINK_FEATURE=""
LIB_PATH=""
if [ "$DYNAMIC" = 1 ]; then
  LINK_FEATURE="bevy/dynamic_linking"
  # The examples are run directly (not through cargo): they need the dylib search path.
  RUSTLIB="$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | sed -n 's/^host: //p')/lib"
  LIB_PATH="$TARGET/debug/deps:$RUSTLIB"
fi

# --- examples --------------------------------------------------------------------------------

# "name feature..." for every [[example]] with required-features.
example_requirements() {
  awk '
    function flush() { if (name != "" && req != "") print name req; name = ""; req = "" }
    /^\[\[example\]\]/ { flush(); inex = 1; next }
    /^\[/ { flush(); inex = 0 }
    inex && /^name[ ]*=/ { split($0, a, "\""); name = a[2] }
    inex && /^required-features/ { n = split($0, a, "\""); for (i = 2; i <= n; i += 2) req = req " " a[i] }
    END { flush() }
  ' crates/bevy_prism/Cargo.toml
}
REQS=$(example_requirements)

# Tracked examples (top-level files), without n_body* and the support modules.
ALL_EXAMPLES=$(git ls-files 'crates/bevy_prism/examples/*.rs' | grep -v '/support/' \
  | xargs -n1 basename | sed 's/\.rs$//' | grep -v '^n_body' | sort)

# Can config $1 build example $2 (required-features satisfied)?
example_buildable() {
  local f
  for f in $(echo "$REQS" | awk -v n="$2" '$1 == n { for (i = 2; i <= NF; i++) print $i }'); do
    cfg_has "$1" "$f" || return 1
  done
  return 0
}

# Examples that run in config none: tracked, buildable with no features, not a benchmark.
default_runs() {
  local e
  for e in $ALL_EXAMPLES; do
    in_list "$e" "$BENCH_EXAMPLES" && continue
    example_buildable none "$e" || continue
    echo "$e"
  done
}

# "example check" lines to run in config $1.
runs_for() {
  local cfg=$1 e c x
  if [ "$cfg" = none ]; then
    for e in $(default_runs); do echo "$e 0"; done
  fi
  echo "$FEATURE_RUNS" | while read -r c e x; do
    [ "$c" = "$cfg" ] && echo "$e $x"
  done
}

example_iters() {  # name check
  case "$1:$2" in
    # grass: the shell phase (U3 and U10: 835 frames) sits inside the script.
    grass:1) echo 1500;;
    material2d:1) echo 360;;
    particle_curves:1) echo 720;;
    vfx_inspector:1) echo 1500;;
    graph_editor:1) echo 7000;;
    graph_basics:1) echo 1800;;
    physarum:*) echo 300;;
    storm_coast:*|firefly_meadow:*) echo 600;;
    four_styles:*) echo 400;;
    material_zoo:*) echo 500;;
    dissolve:*) echo 900;;
    spell_arena:*) echo 1200;;
    neon_2d:*) echo 1000;;
    rock:*|grass:*|material_lab:*|graph_rock:*|graph_water:*) echo 600;;
    *) echo 200;;
  esac
}

# --- helpers ---------------------------------------------------------------------------------

[ "$LIST" = 1 ] || mkdir -p "$OUT"
SUMMARY="$OUT/summary.txt"
RESULTS="$OUT/results.tsv"   # config <TAB> step <TAB> status <TAB> detail <TAB> seconds
[ "$LIST" = 1 ] || : > "$RESULTS"
FAILED=0
ABORT=""
MIN_FREE=999999
PEAK_MB=0
GATE_START=$SECONDS

say() { printf '%s\n' "$*" >&2; }
free_gb() { df -Pk "$ROOT" | awk 'NR == 2 { print int($4 / 1048576) }'; }
note_free() { local f; f=$(free_gb); [ "$f" -lt "$MIN_FREE" ] && MIN_FREE=$f; }
note_size() {
  [ -d "$TARGET" ] || return 0
  local mb; mb=$(du -sm "$TARGET" 2> /dev/null | cut -f1)
  [ -n "$mb" ] && [ "$mb" -gt "$PEAK_MB" ] && PEAK_MB=$mb
}
record() {  # config step status detail seconds
  printf '%s\t%s\t%s\t%s\t%s\n' "$1" "$2" "$3" "$4" "$5" >> "$RESULTS"
  say "[$1] $2: $3 $4 (${5}s)"
  [ "$3" = FAIL ] && FAILED=1
  return 0
}

rm_in_target() {  # only ever deletes inside the repo
  [ "$CAN_DELETE" = 1 ] || { say "refusing to delete outside the repo: $*"; return 1; }
  rm -rf "$@"
}

# Delete the output that is cheapest to regenerate when space is low. Stage 1: executables and
# docs; stage 2: the whole debug dir; below --stop-gb after that: all of target/, and stop.
guard() {
  note_free
  local f; f=$(free_gb)
  [ "$f" -ge "$PRUNE_GB" ] && return 0
  say "disk guard: ${f} GB free (< ${PRUNE_GB}); pruning executables and docs"
  shrink_binaries
  rm_in_target "$TARGET/doc" "$TARGET"/flycheck* 2> /dev/null
  f=$(free_gb)
  if [ "$f" -lt "$PRUNE_GB" ]; then
    say "disk guard: ${f} GB free; deleting ${TARGET#$ROOT/}/debug"
    note_size
    rm_in_target "$TARGET/debug"
    f=$(free_gb)
  fi
  if [ "$f" -lt "$STOP_GB" ]; then
    say "disk guard: ${f} GB free (< ${STOP_GB}); deleting ${TARGET#$ROOT/} and stopping"
    rm_in_target "$TARGET"
    ABORT="disk: only $(free_gb) GB free"
    return 1
  fi
  return 0
}

# Test and example executables are the bulk of target/ (every one links Bevy) and are not needed
# once they ran. Unit-test executables have no extension and no `lib` prefix.
shrink_binaries() {
  [ "$KEEP_BIN" = 1 ] && return 0
  [ "$CAN_DELETE" = 1 ] || return 0
  [ -d "$TARGET/debug/deps" ] || return 0
  find "$TARGET/debug/deps" -maxdepth 1 \( -type f ! -name '*.*' ! -name 'lib*' \) -delete 2> /dev/null
  find "$TARGET/debug/deps" -maxdepth 1 -type d -name '*.dSYM' -exec rm -rf {} + 2> /dev/null
  rm -rf "$TARGET/debug/examples" 2> /dev/null
  return 0
}

# --- the plan --------------------------------------------------------------------------------

print_plan() {
  echo "configs: $CONFIGS"
  echo "steps:   $STEPS"
  echo "target:  $TARGET (delete allowed: $CAN_DELETE)"
  echo "out:     $OUT"
  local c e x
  for c in $CONFIGS; do
    echo "config $c: features='$(cfg_features "$c")'"
    in_list doctests "$STEPS" && in_list "$c" "$DOCTEST_CONFIGS" && echo "  doctests"
    in_list doc "$STEPS" && in_list "$c" "$DOC_CONFIGS" && echo "  rustdoc"
    if in_list examples "$STEPS"; then
      runs_for "$c" | while read -r e x; do
        if [ "$EX_FILTER" = all ] || in_list "$e" "$EX_FILTER"; then
          echo "  example $e (iters $(example_iters "$e" "$x")$([ "$x" = 1 ] && echo ', inspector check'))"
        fi
      done
    fi
  done
}
if [ "$LIST" = 1 ]; then print_plan; exit 0; fi

# --- steps -----------------------------------------------------------------------------------

step_fmt() {
  local base=$BASE t0=$SECONDS
  [ -z "$base" ] && base=$(git describe --tags --abbrev=0 2> /dev/null || echo HEAD~1)
  # Tracked files changed since BASE (committed and working tree); never the unversioned
  # n_body* or website/.
  local files
  files=$(git diff --name-only --diff-filter=ACMR "$base" -- '*.rs' \
    | grep -v -e '/n_body' -e '^website/' -e '^spikes/' || true)
  if [ -z "$files" ]; then
    record - fmt PASS "no .rs file changed since $base" $((SECONDS - t0))
    return
  fi
  local n; n=$(echo "$files" | wc -l | tr -d ' ')
  # rustfmt finds `rustfmt.toml` from each file's directory (examples have their own).
  if echo "$files" | xargs rustfmt --edition 2024 --check > "$OUT/fmt.log" 2>&1; then
    record - fmt PASS "$n files since $base" $((SECONDS - t0))
  else
    record - fmt FAIL "see $OUT/fmt.log ($n files since $base)" $((SECONDS - t0))
  fi
}

# Parses a cargo test log: "suites passed failed".
test_totals() {
  awk '/^test result:/ { s++; p += $4; f += $6 } END { print s + 0, p + 0, f + 0 }' "$1"
}

# "rerun args<TAB>test name" for each failed test of a log.
failed_tests() {
  awk '
    /^test .* \.\.\. FAILED$/ { pend[++n] = $2 }
    /^error: test failed, to rerun pass/ {
      match($0, /`[^`]*`/); a = substr($0, RSTART + 1, RLENGTH - 2)
      for (i = 1; i <= n; i++) print a "\t" pend[i]
      n = 0
    }
  ' "$1"
}

# Run `cargo test` with the common args; $1 config, $2 step name (tests|doctests), rest: cargo args.
run_tests() {
  local cfg=$1 step=$2; shift 2
  local feat; feat=$(link_features "$cfg")
  local fa=(); [ -n "$feat" ] && fa=(--features "$feat")
  local log="$OUT/$cfg-$step.log" t0=$SECONDS
  # Doctests are run by rustdoc, outside cargo's own library path: give them the dylib search path.
  local denv=(); [ -n "$LIB_PATH" ] && denv=("DYLD_FALLBACK_LIBRARY_PATH=$LIB_PATH" "LD_LIBRARY_PATH=$LIB_PATH")
  env ${denv[@]+"${denv[@]}"} cargo test --workspace "$@" ${fa[@]+"${fa[@]}"} > "$log" 2>&1
  local rc=$?
  local totals suites passed failed
  totals=$(test_totals "$log"); read -r suites passed failed <<< "$totals"
  local flaky=0 hard=$failed
  if [ "$failed" -gt 0 ] && [ "$RETRY" = 1 ]; then
    local line args name
    hard=0
    while IFS=$'\t' read -r args name; do
      [ -z "$name" ] && continue
      if echo "$args $name" | grep -Eq "$KNOWN_FLAKY" && ! echo "$args" | grep -q -- '--doc'; then
        say "[$cfg] retrying $name alone ($args)"
        # shellcheck disable=SC2086
        if cargo test $args ${fa[@]+"${fa[@]}"} -- "$name" --exact > "$OUT/$cfg-$step-retry-$name.log" 2>&1; then
          flaky=$((flaky + 1))
          echo "FLAKY $name ($args)" >> "$OUT/$cfg-$step.flaky"
        else
          hard=$((hard + 1))
        fi
      else
        hard=$((hard + 1))
      fi
    done < <(failed_tests "$log")
  fi
  local status=PASS detail="$suites suites, $passed tests, $failed failed"
  [ "$flaky" -gt 0 ] && detail="$detail, $flaky FLAKY (passed alone)"
  if [ "$hard" -gt 0 ] || { [ "$rc" -ne 0 ] && [ "$failed" -eq 0 ]; }; then
    status=FAIL
    [ "$failed" -eq 0 ] && detail="$detail (cargo exit $rc, see $log)"
  elif [ "$flaky" -gt 0 ]; then
    status=FLAKY
  fi
  record "$cfg" "$step" "$status" "$detail|$suites|$passed|$failed|$flaky" $((SECONDS - t0))
}

# `--features` value of the steps that link: the config's plus the dynamic-linking one.
link_features() {
  local f; f=$(cfg_features "$1")
  if [ -n "$LINK_FEATURE" ]; then f="${f:+$f,}$LINK_FEATURE"; fi
  echo "$f"
}

step_clippy() {
  local cfg=$1 feat; feat=$(cfg_features "$cfg")
  local fa=(); [ -n "$feat" ] && fa=(--features "$feat")
  local ea=() e t0=$SECONDS
  # Each tracked example by name (`--examples` would pick up the unversioned n_body*).
  for e in $ALL_EXAMPLES; do
    example_buildable "$cfg" "$e" && ea+=(--example "$e")
  done
  local log="$OUT/$cfg-clippy.log"
  cargo clippy --workspace --lib --tests --benches ${ea[@]+"${ea[@]}"} ${fa[@]+"${fa[@]}"} -- -D warnings > "$log" 2>&1
  local rc=$?
  local warns; warns=$(grep -c -E '^(warning|error)' "$log")
  if [ $rc -eq 0 ]; then record "$cfg" clippy PASS "clean ($((${#ea[@]} / 2)) examples)" $((SECONDS - t0))
  else record "$cfg" clippy FAIL "$warns diagnostics, see $log" $((SECONDS - t0)); fi
}

step_doc() {
  local cfg=$1 feat; feat=$(cfg_features "$cfg")
  local fa=(); [ -n "$feat" ] && fa=(--features "$feat")
  local log="$OUT/$cfg-doc.log" t0=$SECONDS
  RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace ${fa[@]+"${fa[@]}"} > "$log" 2>&1
  if [ $? -eq 0 ]; then record "$cfg" doc PASS clean $((SECONDS - t0))
  else record "$cfg" doc FAIL "see $log" $((SECONDS - t0)); fi
}

run_one_example() {  # config example check
  local cfg=$1 ex=$2 check=$3
  local n; n=$(example_iters "$ex" "$check")
  local bin="$TARGET/debug/examples/$ex" log="$OUT/ex-$cfg-$ex.log" t0=$SECONDS
  local envs=(BEVY_ASSET_ROOT=crates/bevy_prism "PRISM_EXIT_AFTER=$n")
  [ -n "$LIB_PATH" ] && envs+=("DYLD_FALLBACK_LIBRARY_PATH=$LIB_PATH" "LD_LIBRARY_PATH=$LIB_PATH")
  [ "$check" = 1 ] && envs+=(PRISM_INSPECTOR_CHECK=1)
  if [ ! -x "$bin" ]; then
    record "$cfg" "ex:$ex" FAIL "no binary (build failed?)" 0
    return
  fi
  env "${envs[@]}" "$bin" > "$log" 2>&1 &
  local pid=$!
  ( sleep "$EXAMPLE_TIMEOUT"; kill -9 "$pid" 2> /dev/null ) > /dev/null 2>&1 &
  local wd=$!
  wait "$pid"; local rc=$?
  pkill -P "$wd" 2> /dev/null; kill "$wd" 2> /dev/null; wait "$wd" 2> /dev/null
  local verdict; verdict=$(grep -E '^(PASS|FAIL|SKIP)' "$log" | tail -1 | cut -c1-110)
  local label="$ex"; [ "$check" = 1 ] && label="$ex+check"
  if grep -q 'unresolved import' "$log"; then
    record "$cfg" "ex:$label" FAIL "unresolved import in the log" $((SECONDS - t0))
  elif [ $rc -eq 0 ]; then record "$cfg" "ex:$label" PASS "$verdict" $((SECONDS - t0))
  elif [ $rc -eq 77 ]; then record "$cfg" "ex:$label" SKIP "$verdict" $((SECONDS - t0))
  else record "$cfg" "ex:$label" FAIL "rc=$rc ${verdict:-no verdict} ($log)" $((SECONDS - t0)); fi
}

step_examples() {
  local cfg=$1 feat; feat=$(link_features "$cfg")
  local fa=(); [ -n "$feat" ] && fa=(--features "$feat")
  local list=() ba=() e x
  while read -r e x; do
    [ -z "$e" ] && continue
    if [ "$EX_FILTER" = all ] || in_list "$e" "$EX_FILTER"; then
      list+=("$e:$x")
      in_list "$e" " ${ba[*]} " || ba+=("$e")
    fi
  done < <(runs_for "$cfg")
  [ ${#list[@]} -eq 0 ] && return 0
  # One build for every example of the config (one `--example` each: `--examples` would pick up
  # the unversioned n_body*). `--workspace` so the feature resolution, and with it the dependency
  # artifacts, are the same as the tests'.
  local ea=() b t0=$SECONDS
  for b in "${ba[@]}"; do ea+=(--example "$b"); done
  if ! cargo build --workspace "${ea[@]}" ${fa[@]+"${fa[@]}"} > "$OUT/$cfg-examples-build.log" 2>&1; then
    record "$cfg" examples-build FAIL "see $OUT/$cfg-examples-build.log" $((SECONDS - t0))
    for b in "${list[@]}"; do record "$cfg" "ex:${b%%:*}" FAIL "build failed" 0; done
    return
  fi
  record "$cfg" examples-build PASS "${#ba[@]} examples" $((SECONDS - t0))
  for b in "${list[@]}"; do run_one_example "$cfg" "${b%%:*}" "${b##*:}"; done
}

# --- run -------------------------------------------------------------------------------------

say "gate: configs [$CONFIGS], steps [$STEPS], target $TARGET, $(free_gb) GB free, out $OUT"
note_free

if in_list fmt "$STEPS"; then step_fmt; fi

for cfg in $CONFIGS; do
  if [ -n "$ABORT" ]; then
    record "$cfg" all SKIP "not run: $ABORT" 0
    continue
  fi
  say "=== config $cfg ($(cfg_features "$cfg" | sed 's/^$/no features/')) ==="
  if in_list tests "$STEPS"; then
    guard && run_tests "$cfg" tests --lib --tests --no-fail-fast
  fi
  if in_list doctests "$STEPS" && in_list "$cfg" "$DOCTEST_CONFIGS" && [ -z "$ABORT" ]; then
    guard && run_tests "$cfg" doctests --doc --no-fail-fast
  fi
  if in_list clippy "$STEPS" && [ -z "$ABORT" ]; then guard && step_clippy "$cfg"; fi
  if in_list doc "$STEPS" && in_list "$cfg" "$DOC_CONFIGS" && [ -z "$ABORT" ]; then
    guard && step_doc "$cfg"
  fi
  if in_list examples "$STEPS" && [ -z "$ABORT" ]; then guard && step_examples "$cfg"; fi
  note_free; note_size
  [ -n "$ABORT" ] && record "$cfg" all SKIP "stopped: $ABORT" 0
  if [ "$CLEAN_BETWEEN" = 1 ]; then rm_in_target "$TARGET/debug"; else shrink_binaries; fi
done

# --- summary ---------------------------------------------------------------------------------

{
  echo
  echo "Prism gate summary ($(date '+%Y-%m-%d %H:%M'), $((SECONDS - GATE_START)) s, min free ${MIN_FREE} GB, peak target ${PEAK_MB} MB)"
  echo
  printf '%-13s %-14s %-6s %-48s %6s\n' CONFIG STEP STATUS DETAIL TIME
  awk -F'\t' '$2 !~ /^ex:/ {
      d = $4; sub(/\|.*/, "", d)
      printf "%-13s %-14s %-6s %-48s %5ss\n", $1, $2, $3, d, $5
    }' "$RESULTS"
  echo
  echo "Examples:"
  awk -F'\t' '$2 ~ /^ex:/ {
      d = $4; sub(/\|.*/, "", d)
      printf "  %-13s %-26s %-5s %-60s %5ss\n", $1, substr($2, 4), $3, substr(d, 1, 60), $5
    }' "$RESULTS"
  echo
  awk -F'\t' '$3 ~ /^(PASS|FAIL|SKIP|FLAKY)$/ && $2 ~ /^ex:/ { c[$3]++ }
    END { printf "examples: %d PASS, %d FAIL, %d SKIP\n", c["PASS"], c["FAIL"], c["SKIP"] }' "$RESULTS"
  for f in "$OUT"/*.flaky; do [ -f "$f" ] && sed 's/^/  /' "$f"; done 2> /dev/null
  if [ "$FAILED" = 0 ]; then echo "GATE: PASS"; else echo "GATE: FAIL"; fi
} | tee "$SUMMARY"

exit "$FAILED"
