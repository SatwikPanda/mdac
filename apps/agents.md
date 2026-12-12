# `apps/` — Deployable Applications

## Purpose & Boundaries
Contains all user-facing deployable executables and web applications. Domain logic should live in `crates/` (Rust) or pure modules inside the app; `apps/` owns packaging, UI presentation, and runtime wiring.

## Inventory
- `desktop-host/` — Headless CLI host binary launching `MdasEngine` and printing terminal QR code.
- `desktop-tauri/` — Native Tauri v2 GUI desktop application displaying the Host Control Dashboard window.
- `receiver-web/` — Zero-CDN Vite + Preact + TypeScript mobile receiver web application embedded into `mdas-server`.

## Invariants
- Every application here must remain 100% offline-capable on a local LAN with zero internet dependencies.
- Update this `agents.md` whenever a child app directory is added or removed.

## Verification
- Frontend: `cd apps/receiver-web && npm test && npm run build`
- Desktop Host: `cargo build -p desktop-host`
