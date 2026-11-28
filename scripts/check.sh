#!/usr/bin/env bash
# Prism local quality gate: fmt, clippy, tests and docs for the main workspace.
# Usage: ./scripts/check.sh [--spikes]   (--spikes also builds the Phase 0 spikes)
set -euo pipefail
cd "$(dirname "$0")/.."
echo "==> fmt";    cargo fmt --all -- --check
echo "==> clippy"; cargo clippy --workspace --all-targets -- -D warnings
echo "==> test";   cargo test --workspace
echo "==> doc";    RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
if [[ "${1:-}" == "--spikes" ]]; then
  echo "==> spikes"; (cd spikes && cargo build --workspace)
fi
echo "OK"
