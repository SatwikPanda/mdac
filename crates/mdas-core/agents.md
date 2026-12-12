# `crates/mdas-core/` — Core Application Orchestrator

## Purpose & Boundaries
Composes `mdas-net`, `mdas-audio`, and `mdas-server` into a single `MdasEngine` lifecycle usable by both `apps/desktop-host` and future Tauri shells.

## Inventory
- `Cargo.toml` — Crate manifest.
- `src/` — Engine orchestrator implementation.

## Verification
- `cargo test -p mdas-core`
