# `crates/mdas-core/src/` — Core Engine Source

## Purpose & Boundaries
Implements `MdasEngine` coordinating shared `clock_epoch`, LAN NIC selection, audio pipeline, and embedded server fan-out.

## Inventory
- `lib.rs` — Public crate exports.
- `engine.rs` — `MdasEngine`, `EngineConfig`, and end-to-end startup/shutdown tests.

## Verification
- `cargo test -p mdas-core`
