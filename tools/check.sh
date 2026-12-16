#!/bin/bash
# The repository's CI checks (.github/workflows/ci.yml): fmt, clippy -D warnings, tests.
set -e
cd "$(dirname "$0")/.."
cargo fmt --all --check
cargo clippy -q --all-targets -- -D warnings
cargo test -q --workspace >/dev/null
echo "checks: ok"
