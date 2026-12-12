# `crates/` — Reusable Rust Domain Crates

## Purpose & Boundaries
Contains all modular Rust library crates implementing the MDAS protocol, LAN discovery, real-time audio pipeline, embedded server, and core orchestrator.

## Inventory
- `mdas-protocol/` — Wire format (binary v1 + JSON control schemas) and protocol error codes.
- `mdas-net/` — Physical LAN IPv4 discovery (`getifaddrs`) and offline QR SVG/Unicode rendering.
- `mdas-audio/` — `AudioCaptureSource` / `AudioEncoder` seams, WASAPI loopback, `rtrb`, mixer/resampler, `rusty-opus` encoder.
- `mdas-server/` — Embedded Axum HTTP/WS server, `rust-embed` receiver assets, `SessionManager`, `AudioFanout`, `/host` dashboard.
- `mdas-core/` — `MdasEngine` tying together network discovery, audio pipeline, and server lifecycle.

## Invariants
- Keep `mdas-protocol` pure (zero network/audio/OS I/O).
- Use `thiserror` for typed errors across all library crates; never `.unwrap()` on untrusted data.
- Update this `agents.md` whenever a crate is added or removed.

## Verification
- `cargo test --workspace`
