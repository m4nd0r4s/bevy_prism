#!/usr/bin/env bash
# Regenerates the inspector's embedded fonts (see build_fonts.py). Usage: scripts/fonts/build.sh [--check]
# Uses a throw-away venv under $TMPDIR (nothing is installed system-wide).
set -euo pipefail
cd "$(dirname "$0")/../.."
VENV="${TMPDIR:-/tmp}/prism-fonts-venv"
if [[ ! -x "$VENV/bin/python" ]]; then
  uv venv -q "$VENV"
  uv pip install -q --python "$VENV/bin/python" "fonttools==4.69.1" brotli
fi
exec "$VENV/bin/python" scripts/fonts/build_fonts.py "$@"
