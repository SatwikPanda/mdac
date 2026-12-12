# `crates/mdas-protocol/` — Shared Wire Protocol Crate

## Purpose & Boundaries
Defines the canonical binary framing (`0x01` audio, `0x02`/`0x03` time sync), JSON control messages, and error codes shared between desktop Rust crates and the mobile TypeScript receiver.

## Inventory
- `Cargo.toml` — Crate manifest (`bytes`, `serde`, `serde_json`, `thiserror`).
- `src/` — Protocol implementation and unit tests.

## Invariants
- Zero Tokio, Axum, WASAPI, or filesystem dependencies.
- All multi-byte binary fields use Big-Endian byte order.

## Verification
- `cargo test -p mdas-protocol`
