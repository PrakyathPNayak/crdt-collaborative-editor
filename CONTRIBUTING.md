# Contributing to CRDT Collaborative Editor

Thank you for your interest in contributing! This document provides guidelines and information for contributors.

## Getting Started

1. Fork the repository
2. Clone your fork: `git clone https://github.com/YOUR_USERNAME/crdt-collaborative-editor.git`
3. Create a feature branch: `git checkout -b feature/my-feature`
4. Make your changes
5. Run the check suite: `./scripts/check_all.sh`
6. Commit and push your changes
7. Open a pull request

## Development Setup

```bash
# Install Rust (if not already installed)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh

# Build the workspace
cargo build --workspace

# Run all tests
cargo test --workspace

# Run the full check suite (format, lint, test)
./scripts/check_all.sh
```

## Code Style

- Run `cargo fmt --all` before committing
- Ensure `cargo clippy --workspace -- -D warnings` passes with no warnings
- Add doc comments (`///`) to all public types and functions
- Add module-level docs (`//!`) to all modules

## Testing

- Write unit tests for all new functionality
- Property-based tests (using `proptest`) are encouraged for CRDT operations
- Ensure all CRDT implementations satisfy commutativity, associativity, and idempotence
- Run the full test suite before submitting a PR: `cargo test --workspace`

## CRDT Correctness

When modifying CRDT data structures, ensure:

1. **Commutativity**: `merge(a, b) == merge(b, a)`
2. **Associativity**: `merge(merge(a, b), c) == merge(a, merge(b, c))`
3. **Idempotence**: `merge(a, a) == a`

Add property-based tests to verify these invariants.

## Pull Request Process

1. Update documentation if you change public APIs
2. Add tests for new functionality
3. Ensure all CI checks pass
4. Request review from at least one maintainer
5. Squash commits before merging

## Reporting Issues

- Use the issue templates for bug reports and feature requests
- Include reproduction steps for bugs
- Include expected vs actual behavior

## Code of Conduct

Please read and follow our [Code of Conduct](CODE_OF_CONDUCT.md).
