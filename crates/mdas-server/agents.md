# `crates/mdas-server/` — Embedded HTTP, WebSocket, Auth & Fan-Out Server

## Purpose & Boundaries
Hosts the embedded receiver web app (`rust-embed`), manages pairing sessions/PINs/rate-limits/kicks, broadcasts zero-copy `Bytes` audio packets with drop-oldest per-client backpressure, stamps fast-path binary SNTP time sync responses, and exposes a loopback-only Host Control Dashboard (`/host`).

## Inventory
- `Cargo.toml` — Crate manifest (`axum`, `tokio`, `rust-embed`, `mime_guess`, `subtle`, `rand`, `uuid`, `mdas-protocol`, `mdas-net`).
- `src/` — Server modules and integration tests.

## Invariants
- Never compile without `apps/receiver-web/dist/` built first (`rust-embed` requirement).
- Every accepted TCP stream must set `TCP_NODELAY = true`.
- `/host` and `/api/host/*` must reject non-loopback client IP addresses (`!addr.ip().is_loopback()`).

## Verification
- `cargo test -p mdas-server`
