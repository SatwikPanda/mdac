# `crates/mdas-net/` — LAN Interface Discovery & QR Generation

## Purpose & Boundaries
Discovers usable physical LAN IPv4 interfaces while filtering virtual/VPN/APIPA adapters, and renders offline SVG and terminal Unicode QR codes.

## Inventory
- `Cargo.toml` — Crate manifest (`getifaddrs`, `qrcode`, `serde`, `thiserror`).
- `src/` — Discovery and QR modules.

## Invariants
- Never use internet probes (`8.8.8.8`) to determine LAN IP.
- Filter virtual adapters (`vethernet`, `wsl`, `docker`, `tun`, `tap`, `wg`, `vmnet`, `169.254.x.x`).

## Verification
- `cargo test -p mdas-net`
