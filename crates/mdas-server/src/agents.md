# `crates/mdas-server/src/` — Embedded Server Source

## Purpose & Boundaries
Implements static asset serving, session/auth state, bounded zero-copy fan-out, WebSocket handling, and loopback host control API.

## Inventory
- `lib.rs` — Public server exports.
- `assets.rs` — `rust-embed` static file handler for `apps/receiver-web/dist`.
- `session.rs` — `SessionManager`, CSPRNG tokens, constant-time auth, per-IP rate limiting, and receiver metrics registry.
- `fanout.rs` — `AudioFanout` with per-client bounded `VecDeque<Bytes>` (`cap = 25`, 500 ms) drop-oldest queues.
- `ws.rs` — WebSocket upgrade, Origin validation, 3s JOIN timeout, fast-path binary `TIME_SYNC_RESP`, and metrics updates.
- `host_api.rs` — Loopback-only `/host` dashboard UI and `/api/host/*` control routes.
- `server.rs` — `MdasServer::spawn` with `TCP_NODELAY` accept loop, public `/api/session/public`, `/api/health`, and integration tests.

## Verification
- `cargo test -p mdas-server`
