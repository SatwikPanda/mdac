# `apps/desktop-tauri/src/` — Tauri Desktop Host Source

## Purpose & Boundaries
Initializes Tokio, starts `MdasEngine`, opens the native WebView2 window pointed at the localhost Host Dashboard, and tears down cleanly on exit.

## Inventory
- `main.rs` — Desktop GUI entrypoint.

## Verification
- `cargo build -p desktop-tauri`
