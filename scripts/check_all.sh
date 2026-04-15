#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

echo "=== Formatting ==="
cargo fmt --all -- --check

echo "=== Clippy ==="
cargo clippy --workspace -- -D warnings

echo "=== Tests ==="
cargo test --workspace

echo "=== Examples ==="
cargo run --example basic_crdt -p crdt-core --quiet
cargo run --example concurrent_edits -p crdt-core --quiet
cargo run --example scene_collaboration -p crdt-core --quiet

echo "All checks passed!"
