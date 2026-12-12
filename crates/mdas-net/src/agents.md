# `crates/mdas-net/src/` — Network Discovery & QR Source

## Purpose & Boundaries
Implements physical LAN IPv4 ranking and offline QR SVG/Unicode rendering.

## Inventory
- `lib.rs` — Public crate exports.
- `interfaces.rs` — `getifaddrs` wrapper + pure `filter_and_rank_interfaces` logic + unit tests.
- `qr.rs` — Offline SVG and terminal Unicode QR code rendering + unit tests.

## Verification
- `cargo test -p mdas-net`
