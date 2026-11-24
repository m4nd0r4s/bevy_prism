#!/usr/bin/env bash
# Quality gate local do Prism: fmt, clippy, testes e docs do workspace principal.
# Uso: ./scripts/check.sh [--spikes]   (--spikes também compila os spikes da Fase 0)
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
