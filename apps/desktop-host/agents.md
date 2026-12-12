# `apps/desktop-host/` — Runnable Desktop Host Binary

## Purpose & Boundaries
CLI/Desktop executable wrapper around `mdas-core::MdasEngine`. Parses launch flags, prints the LAN pairing URL, localhost Host Dashboard URL, and Unicode QR code, and handles `Ctrl+C` graceful shutdown.

## Inventory
- `Cargo.toml` — Crate manifest (`anyhow`, `mdas-core`, `mdas-audio`, `tokio`, `tracing`, `tracing-subscriber`).
- `src/` — Binary entrypoint.

## Verification
- `cargo build -p desktop-host`
