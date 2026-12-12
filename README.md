# MDAS — Multi-Device Audio Streaming

[![CI](https://github.com/SatwikPanda/mdac/actions/workflows/ci.yml/badge.svg)](https://github.com/SatwikPanda/mdac/actions/workflows/ci.yml)
[![Release](https://github.com/SatwikPanda/mdac/actions/workflows/release.yml/badge.svg)](https://github.com/SatwikPanda/mdac/actions/workflows/release.yml)

**Zero-internet, LAN-only, real-time system audio broadcast from your desktop to multiple phones — with no mobile app installation.**

MDAS turns a desktop computer into an offline local audio broadcast hub. Listeners on iOS Safari and Android Chrome scan a QR code on the desktop screen, tap **Join Audio Session** in their mobile browser, and listen through their own Bluetooth earphones, wired headphones, or phone speakers in synchronized lockstep.

---

## Key Features

- **Zero Internet / Zero External Dependencies:** Works completely offline on a local Wi-Fi router or hotspot. The compiled receiver SPA and WASM Opus decoder are embedded directly inside the desktop binary via `rust-embed` (zero CDNs, public DNS, STUN/TURN, or cloud APIs).
- **No Mobile App Required:** Opens directly in **iOS Safari** and **Android Chrome** over plain `http://<LAN-IP>:<PORT>` + same-origin `ws://` WebSockets without self-signed TLS certificate friction.
- **Windows System Audio Capture:** Uses Windows 10/11 **WASAPI Application Process Loopback** (`EventsShared`, `200 ms` buffer, excluding own PID) so audio is captured cleanly before virtual surround APOs, with a live selector for individual render endpoints or a built-in **Broadcast 3s Test Tone** chime.
- **Encode Once, Fan-Out Zero-Copy:** Resamples capture input to **48 kHz stereo**, encodes once per `20 ms` frame via pure-Rust `rusty-opus` (128 kbps default), wraps packets in immutable `bytes::Bytes`, and distributes to per-client bounded queues (`cap = 25` frames, drop-oldest) with `TCP_NODELAY = true` so a slow Wi-Fi client never stalls other listeners.
- **Synchronized Browser Playback:** Combines a 4-timestamp SNTP clock estimator (`N = 21` lowest-25% RTT quartile + median filter) with a 3-tier PI drift controller (`±8 ms` deadband, `±0.5%`/`±1.5%` rate slewing, `200 ms` hard-resync threshold), `40 ms` PCM frame coalescing, automatic host group-delay coordination, and per-listener manual calibration (`±300 ms`) for Bluetooth earphones.
- **Built-In Host Controls & Receiver Tester:** Native **Tauri v2** desktop UI (`desktop-tauri`) and headless CLI (`desktop-host`) featuring offline SVG/Unicode QR pairing, NIC selection, optional 4-digit PIN, per-device latency/drop telemetry, kick control, and an embedded **Test Receiver in App** pane.

---

## System Architecture

```mermaid
flowchart LR
    subgraph Host["Desktop Host (Windows 10/11 — Tauri v2 + Rust)"]
        OS["Windows Audio Mixer<br/>(All Desktop Apps)"] --> WASAPI["WASAPI Process Loopback<br/>EventsShared 200ms"]
        WASAPI -->|"Lock-free SPSC (rtrb)"| MIX["Stereo Downmix + Linear Resample<br/>48 kHz f32"]
        MIX --> ENC["Single-Pass Opus Encoder<br/>rusty-opus (20 ms, 128 kbps)"]
        ENC --> PKT["20B Header + Opus Packetizer<br/>Monotonic host_ts_us (slewed)"]
        PKT --> FAN["AudioFanout<br/>Immutable Bytes · cap=25 drop-oldest"]
        SNTP_H["SNTP Time Sync Responder<br/>t2 / t3 host timestamps"]
        HTTP["Axum 0.8 HTTP + WS Server<br/>rust-embed SPA · Loopback /host API"]
    end

    FAN -->|"ws:// binary (TCP_NODELAY)"| WS
    SNTP_H <-->|"TIME_SYNC_REQ / RESP"| WS
    HTTP -->|"http://LAN-IP:8765/#s=...&t=..."| SPA

    subgraph Mobile["Mobile Browser Receiver (iOS Safari / Android Chrome — Plain HTTP)"]
        SPA["Preact SPA UI<br/>Volume · Mute · BT Cal · Diagnostics"]
        WS["wsClient<br/>Token auth · Backoff reconnect"] --> DEC["Web Worker (opus.worker.ts)<br/>WASM opus-decoder + Transferable PCM"]
        DEC --> SYNC["TimeSyncEngine (N=21 RTT quartile)<br/>+ DriftController (3-tier PI)"]
        SYNC --> REN["LookAheadBufferRenderer<br/>40 ms coalescing · AudioContext"]
        REN --> BT["Phone OS Audio Routing<br/>Bluetooth A2DP / Wired / Speakers"]
    end
```

### Core Engineering Decisions

| Concern | Design Choice & Rationale |
| :--- | :--- |
| **Plain HTTP vs. Self-Signed HTTPS** | Browsers block `AudioWorklet`, `WebCodecs`, `WebRTC`, `WakeLock`, and `ServiceWorker` outside `[SecureContext]`. Private LAN IPs cannot use public CA certs, and self-signed certs fail on iOS Safari without manual Root CA installation. MDAS runs entirely over **plain `http://` + same-origin `ws://`** using a dedicated Vite **Web Worker WASM Opus decoder** and `AudioContext` `AudioBufferSourceNode` look-ahead scheduling. |
| **Single-Pass Opus + `Bytes` Fan-Out** | Audio is encoded **once** per frame (`O(1)` CPU regardless of listener count) and shared as reference-counted `bytes::Bytes` slices into per-client bounded queues (`cap = 25`), isolating slow listeners without extra copies. |
| **Clock & Playout Sync** | Clients probe host time with `10`-packet fast SNTP bursts on join plus periodic `2s` updates, keeping the best-RTT quartile (`25%`) median to reject asymmetric Wi-Fi downlink spikes. A `120 ms` DTIM jitter buffer floor, slewed `effectiveLeadSec`, and `40 ms` coalesced playback absorb mobile scheduling jitter cleanly. |
| **Zero-Account LAN Security** | Pairing credentials live in the URL `#s=<session_id>&t=<join_token>` fragment (never sent in HTTP paths/Referers), verified with constant-time `subtle` comparison + optional 4-digit PIN + per-IP failure rate limiting (`5` attempts / `30s` -> `60s` block). `/host` and `/api/host/*` are strictly restricted to loopback (`127.0.0.1` / `::1`). |

---

## Repository Structure

```text
mdas/
├── ARCHITECTURE.md               # Authoritative 32-section architectural specification
├── AGENTS.md                     # Root agent architecture & engineering rules
├── README.md                     # Project overview, architecture guide & quick start
├── Cargo.toml                    # Rust Cargo workspace manifest (resolver = "2")
├── .github/workflows/
│   ├── ci.yml                    # Frontend + Windows & Linux Rust CI + agents.md check
│   └── release.yml               # Multi-platform release build & GitHub Release publisher
├── crates/
│   ├── mdas-protocol/            # Pure binary wire format (v1), control schemas, error codes
│   ├── mdas-net/                 # Physical LAN IPv4 interface ranking + offline QR generation
│   ├── mdas-audio/               # AudioCaptureSource / AudioEncoder traits, WASAPI loopback, rtrb, Opus
│   ├── mdas-server/              # Embedded Axum HTTP/WS server, rust-embed assets, SessionManager, fan-out
│   └── mdas-core/                # High-level MdasEngine orchestrating capture, net & server
└── apps/
    ├── desktop-host/             # Headless CLI host executable + terminal Unicode QR
    ├── desktop-tauri/            # Native Tauri v2 desktop GUI application
    └── receiver-web/             # Zero-CDN Vite + Preact + TS + WASM opus-decoder mobile SPA
```

---

## Quick Start

### End Users (Windows)

1. Download the latest release (`v0.0.1`) from [**GitHub Releases**](https://github.com/SatwikPanda/mdac/releases):
   - **Windows Installer:** Run `mdas-desktop-v0.0.1-windows-x86_64-setup.exe` for standard Start Menu installation & uninstaller support.
   - **Portable Executable:** Run `mdas-desktop-v0.0.1-windows-x86_64-portable.exe` directly with zero installation (or extract `mdas-v0.0.1-windows-x86_64-portable.zip` for both GUI and CLI).
2. If prompted by **Windows Defender Firewall**, allow access on **Private networks** so phones on your Wi-Fi can reach port `8765`.
3. Ensure your phone and PC are on the **same Wi-Fi network**, scan the QR code with your phone's camera, and tap **Tap to Join & Listen**.
4. To verify audio locally before guests join, click **Broadcast 3s Test Tone** and **Test Receiver in App** right inside the host window.

### Developers (Build from Source)

#### Prerequisites

- **Rust** (`stable` toolchain via `rustup`)
- **Node.js 22+** and `npm`
- **Windows 10/11** (for WASAPI capture and `desktop-tauri` WebView2 desktop shell; headless `desktop-host` also builds on Linux using `SyntheticSineCapture`)

> **Important Build Order:** `crates/mdas-server` embeds `apps/receiver-web/dist` at compile time via `rust-embed`. Always build `apps/receiver-web` **before** building or testing Rust crates.

```powershell
# 1. Build and test the embedded mobile receiver frontend
cd apps/receiver-web
npm ci
npm run typecheck
npm test
npm run build
cd ../..

# 2. Run all Rust workspace unit & E2E integration tests
cargo test --workspace

# 3. Launch the native desktop GUI host
cargo run -p desktop-tauri

# Or launch the headless CLI host (works on Windows/Linux)
cargo run -p desktop-host -- --port 8765
# Optional flags: --pin 4821 --low-latency --synthetic --device "Speakers"
```

---

## CI/CD & Release Pipeline

- **Continuous Integration ([`.github/workflows/ci.yml`](.github/workflows/ci.yml)):** Runs automatically on every push and pull request targeting `main`:
  - `frontend`: TypeScript strict check (`tsc --noEmit`), Vitest sync/protocol suite, and Vite WASM production bundle.
  - `docs-integrity`: Enforces the recursive `agents.md` invariant across every non-ignored folder.
  - `rust-windows` & `rust-linux`: Compiles and runs full workspace tests with the fresh frontend artifact embedded.
- **Automated Releases ([`.github/workflows/release.yml`](.github/workflows/release.yml)):** Triggered when pushing a version tag (`v*.*.*`) on `main` (or via manual `workflow_dispatch`):
  - Re-verifies frontend tests/build and runs `cargo test --workspace`.
  - Builds and packages **Windows (`x86_64`)** (`mdas-desktop-*-setup.exe` NSIS installer, `mdas-desktop-*-portable.exe`, `mdas-*-portable.zip`, `mdas-host-cli-*.exe`) and **Linux (`x86_64`)** (`desktop-host` CLI tarball).
  - Computes unified `SHA256SUMS.txt` and publishes the release + generated release notes to GitHub Releases.

---

## Troubleshooting

- **Phone cannot load QR URL (`ERR_CONNECTION_TIMED_OUT`):**
  - Check that your Wi-Fi network profile in Windows is set to **Private** (not Public) and inbound TCP port `8765` is allowed in Windows Firewall.
  - Select the active Wi-Fi or Ethernet NIC in **Broadcast Network Interface** if you have multiple adapters.
  - Ensure your router has **AP / Client Isolation** disabled (common on Guest Wi-Fi networks, which block device-to-device LAN traffic).
- **Audio level meter stays flat on Windows:**
  - Verify audio is playing from another app (MDAS excludes its own PID when using Process Loopback) or click **Broadcast 3s Test Tone**, or pick a specific output device from the **Audio Capture Device** dropdown.
- **No sound on iOS Safari after joining:**
  - Check that the physical silent/ring switch on the side of the iPhone is not muted, or toggle playback off and back on from the **Tap to Join & Listen** gesture.
- **Slight echo between wired and Bluetooth earphones:**
  - Open **Manual Fine-Tune** in the phone receiver UI (or check **Automatic Sync Offset** diagnostics) and nudge the `±300 ms` slider on the Bluetooth device until voices align.

---

## Documentation

- [`ARCHITECTURE.md`](./ARCHITECTURE.md) — Full 32-section architectural specification, browser security matrix, protocol binary layout, and engineering decisions.
- [`AGENTS.md`](./AGENTS.md) — Workspace rules, module seams, and the mandatory recursive `agents.md` protocol.
