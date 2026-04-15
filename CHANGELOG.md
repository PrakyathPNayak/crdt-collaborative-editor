# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - 2024-01-01

### Added

- Core CRDT data structures: HLC, LWWRegister, ORMap
- Scene graph with Transform, Physics, Visual, and Meta components
- WebSocket collaboration server with room management
- MessagePack-based wire protocol
- Property-based tests for CRDT invariants
- Full-state sync for late-joining clients
- Unique replica ID assignment per client connection

### Fixed

- ORMap merge now determines removal status before merging values, preventing
  removed entry values from contaminating live entries (SEC violation fix)
- Server uses sender's replica ID instead of hardcoded 0 for causal ordering
