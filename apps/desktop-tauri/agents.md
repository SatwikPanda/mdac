# `apps/desktop-tauri/` — Native Tauri v2 Desktop Application

## Purpose & Boundaries
Provides a native desktop window (WebView2 on Windows) hosting the MDAS Host Control Dashboard (`http://127.0.0.1:<PORT>/host`) while running `MdasEngine` inside the same process.

## Inventory
- `Cargo.toml` — Tauri v2 crate manifest.
- `build.rs` — `tauri_build::build()` script.
- `tauri.conf.json` — Tauri v2 application metadata and icon configuration.
- `capabilities/` — Tauri v2 window capability permissions.
- `gen/` — Auto-generated Tauri capability/config schemas.
- `icons/` — Application icon assets (`32x32.png`, `icon.ico`).
- `src/` — Rust Tauri entrypoint bootstrapping `MdasEngine` and creating the GUI window.

## Invariants
- Always shut down `MdasEngine` cleanly when the Tauri app exits (`RunEvent::Exit`).
- Build `apps/receiver-web` (`npm run build`) before building `desktop-tauri` because `mdas-server` embeds `receiver-web/dist`.

## Verification
- `cargo build -p desktop-tauri`
