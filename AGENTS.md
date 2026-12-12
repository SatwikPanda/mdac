# MDAS — Root Agent Architecture & Engineering Guidelines

This repository implements **MDAS** (Multi-Device Audio Streaming), a zero-internet, LAN-based real-time audio broadcast platform specified in [ARCHITECTURE.md](./ARCHITECTURE.md).

Every coding agent working in this repository **MUST** obey the repository structure, recursive `agents.md` protocol, and SOTA engineering guardrails below.

---

## 1. Complete Repository Structure

```text
mdas/                                   # Root workspace (AGENTS.md, Cargo.toml, ARCHITECTURE.md)
├── ARCHITECTURE.md                     # Authoritative system architecture & technical decisions
├── AGENTS.md                           # Root agent rules, SOTA practices, and folder creation rules
├── README.md                           # Project overview, architecture diagram, quick start & CI/CD docs
├── Cargo.toml                          # Rust Cargo workspace manifest (resolver = "2")
├── .gitignore                          # Excludes target/, node_modules/, dist/, logs
├── .github/                            # GitHub Actions CI/CD automation
│   └── workflows/                      # ci.yml (PR/main checks) & release.yml (v*.*.* multi-platform release)
├── crates/                             # Reusable, testable Rust domain crates
│   ├── mdas-protocol/                  # Binary packet wire format (v1), JSON control messages, error codes
│   │   └── src/
│   ├── mdas-net/                       # Physical LAN IPv4 discovery (getifaddrs) + offline SVG/UTF-8 QR
│   │   └── src/
│   ├── mdas-audio/                     # AudioCaptureSource / AudioEncoder traits, WASAPI loopback, rtrb, mixer, Opus
│   │   └── src/
│   ├── mdas-server/                    # Embedded Axum HTTP/WS server, rust-embed assets, SessionManager, AudioFanout
│   │   └── src/
│   └── mdas-core/                      # High-level MdasEngine orchestrating capture, net, and server
│       └── src/
└── apps/                               # Deployable executables and web applications
    ├── desktop-host/                   # Headless CLI host binary + terminal QR code
    │   └── src/
    ├── desktop-tauri/                  # Native Tauri v2 GUI desktop application
    │   ├── capabilities/
    │   ├── icons/
    │   └── src/
    └── receiver-web/                   # Zero-CDN Vite + Preact + TS + WASM opus-decoder mobile receiver SPA
        ├── public/                     # Static media assets (silent.wav for iOS audio anchor)
        └── src/
            ├── protocol/               # TypeScript binary packet parser & control schemas
            ├── sync/                   # 4-timestamp SNTP engine + Min-RTT/Median filter + 3-tier PI drift controller
            ├── audio/                  # WASM opus-decoder worker wrapper, LookAheadBufferRenderer, iOS anchor
            ├── net/                    # Same-origin ws:// client, # fragment token parser, backoff & visibility recovery
            └── ui/                     # Dark-room Preact UI (Join, Player, Volume, ±250ms BT Calibration, Diagnostics)
```

---

## 2. Recursive `agents.md` Protocol (Mandatory)

1. **Every non-ignored directory** (`crates/*`, `apps/*`, `src/*`, `public/*`, etc. — excluding generated `target/`, `node_modules/`, `dist/`, `.git/`) **MUST contain an `agents.md` file**.
2. Every `agents.md` MUST concisely document:
   - **Folder Purpose & Boundaries:** What this folder owns and what it explicitly does *not* own.
   - **Inventory:** Every file and child directory inside it with a 1-line responsibility summary.
   - **Invariants & Allowed Dependencies:** Upstream/downstream rules (e.g., `mdas-protocol` has zero I/O; `sync/` has zero DOM/audio-context imports).
   - **Verification Commands:** Exact command(s) to test/typecheck/build this folder's scope.
3. **Synchronization Rule:** Whenever you create, rename, move, or delete *any* file or directory, you **MUST** update that folder's `agents.md` (and its parent folder's `agents.md` if a subdirectory was added/removed) in the **same turn**.

---

## 3. File & Folder Creation Guidelines

1. **Where Code Goes:**
   - Put reusable Rust domain logic, protocols, and I/O adapters in `crates/<crate-name>/src/`.
   - Put runnable host binaries and web apps in `apps/<app-name>/`.
   - Never dump loose scripts or shared helpers into the root directory.
2. **Naming Conventions:**
   - **Rust:** `snake_case.rs` modules, `PascalCase` types/traits, `SCREAMING_SNAKE_CASE` constants, `kebab-case` crate directories (`mdas-*`).
   - **TypeScript / Preact:** `camelCase.ts` for logic modules, `PascalCase.tsx` for Preact components, `*.test.ts` colocated next to the pure module under test.
3. **Cohesion & File Size Guardrails:**
   - Keep modules focused (~80–350 lines). Split only along genuine responsibility boundaries (e.g., pure math vs. OS I/O).
   - Prefer flat, readable directories over deep enterprise folder hierarchies (`helpers/`, `managers/`, `factories/`, `impl/` are forbidden).
4. **Build Order Dependency:**
   - `crates/mdas-server` embeds `apps/receiver-web/dist` at compile time via `rust-embed`. Always build `apps/receiver-web` (`npm run build`) before building or testing `mdas-server`, `mdas-core`, or `desktop-host`.

---

## 4. SOTA Industry Abstraction & Coding Practices (Anti-Overengineering Guardrails)

Agents **MUST** follow these standards and avoid unnecessary abstraction bloat:

1. **Rule of Three & Earned Abstractions:**
   - Only introduce traits or interfaces at **explicit architectural seams**:
     - `AudioCaptureSource` (swaps WASAPI loopback vs. `SyntheticSineCapture` vs. future CoreAudio/PipeWire).
     - `AudioEncoder` (swaps `RustyOpusEncoder` vs. future `libopus` C FFI).
     - `AudioRenderer` (swaps `LookAheadBufferRenderer` on plain HTTP vs. `AudioWorkletRenderer` on HTTPS).
   - **Do NOT** invent single-implementation `Service` / `Repository` / `Factory` / `Provider` wrappers, generic event buses, or multi-layer DTO mappers. Direct structs and free functions are preferred everywhere else.
2. **Functional Core, Imperative Shell:**
   - Pure logic (binary packet codecs, NIC ranking, channel downmixing/resampling, SNTP min-RTT/median filtering, 3-tier PI drift math) **must contain zero OS, network, Tokio, or DOM dependencies** and must have deterministic unit tests.
   - Imperative shells (`wasapi_win.rs`, `ws.rs`, `wsClient.ts`, `renderer.ts`) stay thin and delegate decisions to the pure core.
3. **Real-Time Audio Thread Isolation:**
   - OS audio capture callbacks (`wasapi_win.rs`) MUST **never** allocate on the heap (beyond pre-allocated buffers), acquire async/blocking mutexes, log synchronously, or perform I/O. Transfer frames solely via lock-free `rtrb` ring buffers.
4. **Zero-Copy Hot Paths & Backpressure Isolation:**
   - Encode Opus **once** per frame (`O(1)` CPU), wrap in immutable `bytes::Bytes`, and clone reference-counted pointers to per-client bounded queues (`cap = 12` frames) with **drop-oldest** eviction.
   - Always enable `TCP_NODELAY = true` on streaming sockets.
   - Across JS main-thread <-> Web Worker boundaries, decode in the worker and transfer PCM `Float32Array` ownership via `Transferable` `ArrayBuffer`s.
5. **Typed Errors & Strict Typing:**
   - Use `thiserror` for structured domain errors in `crates/*`; use `anyhow` only in binary entrypoints (`apps/desktop-host`).
   - **Zero `.unwrap()` / `.expect()`** on untrusted network bytes, user input, or hardware audio operations in runtime paths.
   - TypeScript must compile cleanly under `"strict": true` with **zero `any`** types.
6. **Browser Security Honesty:**
   - Never require `[SecureContext]`-only APIs (`AudioWorklet`, `WebCodecs`, `RTCPeerConnection`, `WebTransport`, `navigator.audioSession`, `navigator.wakeLock`, `ServiceWorker`) on the default plain `http://<LAN-IP>` path. Feature-detect them only as progressive enhancements.
   - Zero external CDNs, fonts, analytics, or internet APIs anywhere in the codebase.
7. **Verification Before Completion:**
   - Frontend: `npx tsc --noEmit && npm test && npm run build`
   - Rust: `cargo test --workspace && cargo build --workspace`
   - Docs: Verify every modified/created folder has an accurate `agents.md`.
