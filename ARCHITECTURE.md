# Architecture Specification: LAN-Based Multi-Device Audio Streaming Platform

| Attribute | Value |
| :--- | :--- |
| **Document Version** | `1.0.0-arch` |
| **Status** | Ratified Architectural Specification (Pre-Implementation) |
| **Research Date** | `2026-12-12` |
| **Primary Host Target** | Windows 10/11 (x86_64) — Future: macOS 14.6+ (Apple Silicon / x86_64), Linux (PipeWire) |
| **Primary Receiver Targets** | iOS Safari (iOS 16.4+), Android Chrome (Android 10+), Chromium-based mobile browsers |
| **Network Requirement** | Local Area Network (LAN / Wi-Fi / Ethernet) only — **Zero Internet Dependency** |
| **Deliverable Path** | `ARCHITECTURE.md` |

---

## 1. Executive Summary

This document specifies the production-grade architecture for a cross-platform, zero-internet, LAN-based multi-device audio streaming platform. The platform enables a desktop host (initially Windows 10/11) to capture system-wide playback audio in real time, encode it once into low-latency Opus frames, and broadcast those frames over a local network to an arbitrary group of mobile smartphones running an embedded web application—requiring **no native mobile app installation**, **no external servers**, and **no internet connectivity**. Each listener connects their Bluetooth earphones (or wired headphones/speakers) to their own phone via standard OS audio routing and hears synchronized audio simultaneously.

### Core Architectural Thesis

1. **The Secure Context vs. Zero-Friction Onboarding Dilemma:**
   Modern browser specifications gate several high-profile media and networking APIs behind `[SecureContext]` (`https://` or `localhost`)—specifically `AudioWorkletNode`, `WebCodecs.AudioDecoder`, `RTCPeerConnection` (WebRTC), `WebTransport`, `navigator.serviceWorker`, `navigator.audioSession`, `navigator.wakeLock`, `AudioContext.setSinkId()`, and `crypto.subtle`. However, on an offline LAN with RFC 1918 private IPv4 addresses (`192.168.x.x`, `10.x.x.x`), public Certificate Authorities cannot issue certificates, and self-signed TLS certificates cause fatal `wss://` connection failures on iOS Safari (`OSStatus Error -9807`) unless users manually install and fully trust a custom Root CA profile in iOS Settings.
   - **Ratified Strategy (Dual-Mode Progressive Enhancement):**
     - **Primary MVP Mode (Default):** Plain HTTP LAN origin (`http://<LAN-IP>:<PORT>`) with same-origin WebSockets (`ws://<LAN-IP>:<PORT>/ws`). Zero certificate warnings, zero manual OS trust steps, immediate QR-to-audio onboarding on both iOS Safari and Android Chrome. By serving the receiver UI from the same `local` address space as the WebSocket endpoint, the app avoids cross-space Chrome Local Network Access (LNA) blocks.
     - **Audio Pipeline Designed for Plain HTTP:** Instead of relying on `AudioWorklet` or `WebCodecs` (which fail on non-HTTPS private IPs), the receiver decodes raw Opus frames inside a **Web Worker running self-hosted WASM `libopus`** (`opus-decoder`), transfers decoded `Float32Array` PCM channels via zero-copy `Transferable` messages, and schedules playback using a **Look-Ahead `AudioBufferSourceNode` Scheduler** with continuous `playbackRate` micro-nudging (`±0.5%`) for clock-drift correction—all of which are fully supported on plain HTTP LAN origins.
     - **Optional Post-MVP HTTPS Mode:** Power users with fixed home setups can opt into a one-time Local Root CA / `mkcert`-style HTTPS mode. At runtime, the exact same frontend inspects `window.isSecureContext` and progressively enables `AudioWorkletNode` resampling, `navigator.audioSession.type = 'playback'`, `navigator.wakeLock`, `ServiceWorker` PWA installation, and optional microphone acoustic calibration.

2. **Desktop Host Stack:**
   A **Tauri v2** desktop shell wrapping a **Rust + Tokio + Axum 0.8** embedded HTTP/WebSocket server, with the pre-built mobile receiver SPA and WASM binary compiled directly into the executable via `rust-embed`. Audio capture uses **WASAPI Shared-Mode Loopback** on Windows (behind an OS-abstracted capture trait supporting **macOS Core Audio Process Taps** and **Linux PipeWire Monitor Streams**), bridged via a lock-free SPSC ring buffer (`rtrb`), resampled to 48 kHz stereo (`rubato`), and encoded **once** per 20 ms frame using **vendored `libopus` (`opus-codec`)**.

3. **One-to-Many Distribution:**
   Encoded frames are wrapped in an immutable `bytes::Bytes` buffer (Arc-backed reference-counted slice) and fanned out to per-client bounded `tokio::sync::mpsc` queues (`TCP_NODELAY = true`) with **drop-oldest backpressure**, ensuring one slow Wi-Fi client never stalls or induces bufferbloat on other receivers.

4. **Realistic Audio Synchronization:**
   Using a Snapcast-inspired architecture, the host stamps each audio frame with a monotonic sample-derived microsecond timestamp (`host_ts_us`). Clients run a 4-timestamp SNTP-style clock sync (`t1..t4`) filtered through a sliding-window minimum-RTT quartile + median filter (`N = 21`) and anchored to `AudioContext.getOutputTimestamp()`.
   - **Target Sync Accuracy:** **±5–15 ms** across wired/calibrated devices; **±15–35 ms** across heterogeneous Bluetooth A2DP earphones once per-device latency compensation is applied. Because Bluetooth A2DP introduces 120–300+ ms of variable codec delay and iOS Safari does not reliably expose A2DP delay via `AudioContext.outputLatency`, the architecture explicitly combines `outputLatency` probing (where available on Android Chrome) with a **±300 ms per-device calibration slider** and a host audio/visual sync pulse helper.

---

## 2. Product Vision and Problem Statement

### 2.1 Vision

Turn any desktop computer into an instantaneous, zero-infrastructure local wireless audio broadcast hub. Anyone within Wi-Fi range scans a QR code, taps "Join", and listens to the desktop's live system audio through their own smartphone and personal Bluetooth earphones—whether watching a movie together late at night, sharing gameplay audio, hosting a silent group presentation, or listening in a multi-listener studio.

### 2.2 Problem Statement

Existing wireless audio sharing solutions fail on at least one critical dimension:
- **Bluetooth Multipoint / Auracast Limitations:** Standard Bluetooth Classic A2DP from a PC is typically limited to 1–2 simultaneous audio sinks, suffers range limits, and cannot share across incompatible earphone brands; Bluetooth LE Audio / Auracast requires specialized hardware support across both host and all receiver earbuds that remains fragmented.
- **Native Mobile Apps Create Friction:** Requiring guests to download an iOS/Android app from an app store fails when there is no internet, introduces OS permission friction, and breaks spontaneous group viewing.
- **Internet-Dependent Streaming (Discord/Zoom/RTMP):** External relay servers add unnecessary latency, fail completely offline, and introduce account/privacy barriers.
- **Naive Browser Streaming Fails on Mobile:** Simply piping raw HTTP audio or WebRTC from a PC fails due to browser `[SecureContext]` bans on private IPs, iOS Safari `decodeAudioData()` Opus bugs, WASAPI silence stalls, Bluetooth A2DP latency variance (120–300+ ms), and hardware crystal clock drift between devices.

### 2.3 Core Engineering Challenges Solved by This Specification

1. Delivering deterministic, cross-browser Opus decoding and sample-accurate playback scheduling over a plain `http://<LAN-IP>` origin without requiring certificate installation.
2. Designing an offline-only, single-encode, zero-copy multi-client distribution pipeline in Rust with bounded per-client backpressure.
3. Synchronizing heterogeneous mobile audio hardware clocks and opaque Bluetooth A2DP pipelines within human-perceptible movie-watching tolerances.
4. Handling real-world OS/network faults: WASAPI silence gaps, audio device switching, virtual network adapters (WSL/Docker/VPN), Wi-Fi jitter, iOS Safari tab suspension, and Chrome Local Network Access policies.

---

## 3. Functional Requirements

| ID | Category | Requirement | Priority |
| :--- | :--- | :--- | :--- |
| **FR-01** | Host Capture | Capture desktop system-wide loopback audio (not microphone) from any active Windows audio application. | MVP |
| **FR-02** | Host Capture | Support selecting a specific output audio endpoint or following the OS default render device automatically. | MVP |
| **FR-03** | Host Capture | Continuously emit synchronized stream timing even during desktop audio silence (preventing receiver starvation). | MVP |
| **FR-04** | Host Encoding | Normalize arbitrary capture sample rates/channel layouts to 48 kHz stereo and encode once into Opus frames. | MVP |
| **FR-05** | Host Server | Embed and serve the complete mobile receiver web application and WASM assets locally over HTTP without external CDNs. | MVP |
| **FR-06** | Host Network | Automatically discover physical LAN IPv4 interfaces while filtering out loopback, APIPA, WSL, Docker, and VPN virtual adapters. | MVP |
| **FR-07** | Host Network | Allow manual network interface selection when a host has multiple active physical NICs (e.g., Ethernet + Wi-Fi). | MVP |
| **FR-08** | QR Pairing | Generate and display an offline SVG QR code encoding the LAN URL, port, session ID, and ephemeral join token. | MVP |
| **FR-09** | QR Pairing | Support one-click QR/token regeneration, invalidating prior unauthenticated join links without dropping active authorized listeners (configurable). | MVP |
| **FR-10** | Session Control | Provide host controls to Start, Pause, Resume, and Stop the active streaming session. | MVP |
| **FR-11** | Device Mgmt | Display active listener count, connected device names/browser agents, connection health, RTT, buffer health, and per-device offset. | MVP |
| **FR-12** | Device Mgmt | Allow the host to disconnect/remove ("kick") an individual receiver and enforce a configurable maximum receiver cap. | MVP |
| **FR-13** | Receiver Join | Open directly from phone camera QR scan into mobile browser, display session metadata, and allow joining with one tap (optional nickname/PIN). | MVP |
| **FR-14** | Receiver Audio | Unlock browser `AudioContext` on user tap, decode Opus frames continuously, buffer, and output audio through phone OS routing (speakers/Bluetooth). | MVP |
| **FR-15** | Receiver Controls | Provide independent per-receiver volume slider, mute toggle, connection status, buffer health indicator, and Leave button. | MVP |
| **FR-16** | Synchronization | Synchronize playback timelines across all connected mobile receivers via host timestamps and bidirectional clock-offset estimation. | MVP |
| **FR-17** | Sync Calibration | Provide per-receiver manual latency calibration offset (`-300 ms` to `+300 ms`) to compensate for unexposed Bluetooth A2DP codec delays. | MVP |
| **FR-18** | Resilience | Automatically reconnect WebSocket and resynchronize audio buffers after temporary Wi-Fi drops, router glitches, or foreground recovery. | MVP |
| **FR-19** | Resilience | Automatically recover from desktop audio endpoint changes (`AUDCLNT_E_DEVICE_INVALIDATED`) and host sleep/wake transitions. | MVP |
| **FR-20** | Security | Require session token validation during WebSocket upgrade, optional 4-digit PIN verification, rate limiting, and origin validation. | MVP |
| **FR-21** | Host UX | Minimize desktop host to system tray while streaming continues uninterrupted in the background. | Post-MVP |
| **FR-22** | Discovery | Advertise service via mDNS (`_mdas._tcp.local.`) as an optional companion convenience URL alongside the primary IPv4 QR code. | Post-MVP |
| **FR-23** | Quality | Support host-selectable audio quality profiles (Low-Latency 10 ms, Balanced Movie 20 ms 128 kbps, High-Bitrate 192 kbps, Bandwidth Saver 64 kbps). | Post-MVP |
| **FR-24** | Sync Tooling | Provide an interactive Host Audio/Visual Clap-Pulse calibration helper so users can align Bluetooth earbuds visually/audibly in seconds. | Post-MVP |
| **FR-25** | HTTPS Mode | Provide optional Local Root CA generation and TLS listener (`https://` / `wss://`) to unlock `AudioWorklet`, `navigator.audioSession`, and PWA install. | Post-MVP |
| **FR-26** | Cross-Platform | Extend system audio capture backends to macOS 14.6+ (`AudioHardwareCreateProcessTap`) and Linux (`PipeWire` monitor streams). | Post-MVP |
| **FR-27** | Per-App Capture | Support per-application audio capture (e.g., capture only VLC/browser, excluding Discord/system notifications) via Windows `AUDIOCLNT_ACTIVATION_TYPE_PROCESS_LOOPBACK`. | Future |

---

## 4. Non-Functional Requirements

| ID | Attribute | Target / Constraint | Rationale / Measurement Basis |
| :--- | :--- | :--- | :--- |
| **NFR-01** | **Zero Internet Dependency** | 100% functional with router WAN port physically unplugged; 0 external DNS/HTTP/STUN/CDN requests. | Core constraint: must work in offline environments and isolated LANs. |
| **NFR-02** | **End-to-End Audio Latency** | **150–220 ms** default Movie Mode (excluding phone OS/BT A2DP delay); **80–120 ms** Low-Latency Mode (wired). | Balances Wi-Fi jitter absorption with comfortable lip-sync on desktop video playback (host can also apply media player audio advance if watching on TV/monitor). |
| **NFR-03** | **Inter-Device Sync Error** | **≤ ±15 ms** (wired / calibrated); **≤ ±35 ms** (calibrated heterogeneous Bluetooth earphones). | Below ~30–40 ms, echo between adjacent listeners is minimal; beyond ~50 ms, speech/transient doubling becomes distracting. |
| **NFR-04** | **Desktop CPU Overhead** | `< 5%` of a single modern x86_64 core at 10 receivers; `< 12%` at 20 receivers (theoretical target). | Must not starve 4K video decoding or games running concurrently on the host PC. |
| **NFR-05** | **Desktop Memory Footprint** | `< 80 MB` RSS idle/active (excluding OS WebView2 host UI; `< 30 MB` in tray-only / headless service). | Lightweight Rust native service vs. Electron (~200+ MB). |
| **NFR-06** | **Mobile CPU & Battery** | Single Web Worker WASM decode + lightweight Preact UI (`< 10%` single mobile core, zero 60 fps canvas loops when idle). | Enables 2–3 hour movie sessions without thermal throttling. |
| **NFR-07** | **Per-Receiver Bandwidth** | `~136–150 kbps` (~17–19 KB/s) at 128 kbps Opus including framing/WS overhead. | 20 receivers consume ~3.0 Mbps total, fitting comfortably within standard 5 GHz Wi-Fi airtime. |
| **NFR-08** | **Onboarding Time** | `< 10 seconds` from QR scan to active audio playback on iOS Safari and Android Chrome. | No app installs, no certificate profiles, no account creation. |
| **NFR-09** | **Fault Tolerance** | Recover audio within `< 2 seconds` after transient Wi-Fi drop (`< 5 s`) or Windows audio device switch. | Prevents manual session restarts during movie playback. |
| **NFR-10** | **Maintainability & Modularity** | Strict crate/module boundaries; audio capture, codec, protocol, sync, and UI independently unit-testable. | Enables parallel development by engineers or coding agents. |

---

## 5. Core Features

1. **System Audio Loopback Engine (Desktop):** Captures mixed OS render audio via WASAPI loopback (Windows) with automatic silence-frame synthesis during idle periods, automatic endpoint-change recovery, and real-time peak/RMS metering.
2. **Single-Pass Opus Encoder & Binary Packetizer:** Resamples captured audio to 48 kHz stereo and encodes 20 ms frames once via `libopus`, prepending a compact 20-byte big-endian binary header containing protocol version, sequence number, and host capture timestamp.
3. **Zero-Dependency Embedded Web Server:** Axum 0.8 HTTP + WebSocket server embedded inside the Tauri v2 host process, serving the compiled receiver frontend (`index.html`, JS bundle, `opus-decoder.wasm`, SVG icons) directly from binary memory (`rust-embed`).
4. **LAN Interface Selector & QR Pairing:** Filters physical NICs using `getifaddrs` heuristics, renders a scannable QR code containing `http://<LAN-IP>:<PORT>/#s=<session_id>&t=<join_token>`, and supports optional 4-digit PIN protection.
5. **Browser Receiver with WASM Opus Worker:** Pure browser-based receiver running on iOS Safari and Android Chrome over plain HTTP, decoding Opus inside a dedicated Web Worker (`opus-decoder` WASM) and playing back via `AudioContext` look-ahead scheduling.
6. **Multi-Device Fan-Out & Backpressure Isolation:** Reference-counted `Bytes` broadcast with bounded per-connection queues and `TCP_NODELAY`, preventing head-of-line stalling across heterogeneous Wi-Fi devices.
7. **Distributed Clock Synchronization & Drift Control:** Continuous 4-timestamp SNTP-style clock alignment with median/min-RTT outlier rejection, `AudioContext.getOutputTimestamp()` anchoring, and 3-tier `playbackRate` drift control (`±0.5%` imperceptible rate nudging).
8. **Host & Receiver Controls:** Host dashboard for session start/pause/stop, receiver inspection, device removal, and QR regeneration; receiver UI for Join/Leave, Volume/Mute, Sync Calibration slider (`±300 ms`), and real-time buffer/RTT diagnostics.

---

## 6. Additional Recommended Features

Features below are evaluated strictly on product value, complexity, performance impact, and module dependencies.

| Feature | Category | Problem Solved | MVP Necessary? | Complexity | Performance Impact | Module Dependencies |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **One-Tap Join & Device Nickname** | UX | Eliminates typing; identifies whose phone is connected in host list (`"Alex's iPhone"`). | **MVP** | Low | Negligible | `receiver-join`, `protocol`, `receiver-registry` |
| **QR Code & Token Regeneration** | Security / UX | Invalidates old photographed QR links if an unwanted person glimpsed the screen. | **MVP** | Low | Negligible | `session-manager`, `qr-generator` |
| **Optional 4-Digit Session PIN** | Security | Prevents unauthorized users on shared/campus Wi-Fi from joining even if they sniff HTTP traffic. | **MVP** | Low | Negligible | `session-manager`, `ws-auth`, `receiver-join` |
| **Per-Device Volume & Mute** | Audio / UX | Lets each listener independently adjust volume beyond phone hardware steps. | **MVP** | Low | Negligible (`GainNode`) | `playback-engine`, `receiver-ui` |
| **Connection Quality Indicator** | UX / Diag | Shows Green/Amber/Red status based on RTT jitter, packet drops, and buffer margin. | **MVP** | Low | Negligible | `sync-controller`, `metrics` |
| **Auto-Reconnect with Exponential Backoff** | Reliability | Recovers silently from brief Wi-Fi roaming or iOS brief backgrounding. | **MVP** | Medium | Low (backoff capped at 5 s) | `ws-client`, `recovery-manager`, `session-manager` |
| **Per-Device Sync Offset Slider (`±300 ms`)** | Audio / Sync | Compensates for unexposed Bluetooth A2DP delays (120–300 ms), especially on iOS Safari. | **MVP** | Low | Zero | `sync-controller`, `receiver-ui` |
| **Max Receiver Limit & Kick Control** | Host / Sec | Prevents Wi-Fi airtime collapse or unauthorized guests consuming host slots. | **MVP** | Low | Negligible | `receiver-registry`, `ws-manager` |
| **Dark / Light Theme (Dark Default)** | UX | Prevents blinding smartphone screens in a dark movie-watching room. | **MVP** | Low | Zero | `receiver-ui`, `desktop-ui` |
| **Audio/Visual Clap-Pulse Sync Helper** | Audio / Sync | Plays a rhythmic 1 Hz tick + visual flash on host and receiver so users dial BT offset by ear/eye in 5 s. | **Post-MVP** | Low | Zero when inactive | `sync-coordinator`, `receiver-ui` |
| **Selectable Audio Quality Profiles** | Audio / Perf | Lets host trade latency (`10 ms`) vs. bitrate (`64/128/192 kbps`) for congested 2.4 GHz Wi-Fi. | **Post-MVP** | Medium | Reduces bandwidth/CPU on low profile | `audio-encoder`, `session-manager`, `protocol` |
| **Mono Downmix Option** | Bandwidth / A11y | Halves required bitrate (~64 kbps transparent) or assists users sharing one earbud per ear. | **Post-MVP** | Low | Saves ~30–50% bandwidth | `resampler`, `audio-encoder` |
| **System Tray & Headless Background Mode** | Desktop UX | Keeps server running without an open desktop window during movie playback. | **Post-MVP** | Low | Saves WebView RAM (~40–80 MB) | `desktop-bootstrap`, `tauri-tray` |
| **mDNS Companion URL (`hostname.local`)** | Networking | Stable human-readable URL across DHCP IP changes on iOS/Windows (fallback to IPv4 on Android). | **Post-MVP** | Medium | Minimal (occasional multicast) | `network-discovery`, `mdns-advertiser` |
| **Host Video-Delay Guidance / Lip-Sync Offset** | UX / Audio | Tells user exact host delay (e.g., `-150 ms` audio track advance in VLC/MPC-HC) so TV/monitor matches phones. | **Post-MVP** | Low | Zero | `desktop-ui`, `sync-coordinator` |
| **Optional Local Root CA HTTPS Mode** | Security / API | Unlocks `AudioWorklet`, `navigator.audioSession`, `WakeLock`, and PWA install for fixed home setups. | **Post-MVP** | High | Slight TLS overhead (`rustls`) | `cert-manager`, `http-server`, `playback-engine` |
| **Adaptive Bitrate (ABR) on Congestion** | Audio / Net | Automatically steps Opus bitrate down (128 -> 96 -> 64 kbps) if multiple clients show queue drops. | **Advanced / Future** | High | Dynamic; prevents stalls | `metrics`, `audio-encoder`, `distributor` |
| **Per-Application Loopback Capture (Windows)** | Audio | Streams only VLC/Chrome audio while suppressing OS notification dings (`PROCESS_LOOPBACK`). | **Advanced / Future** | High | Negligible | `audio-capture-win` |
| **Acoustic Mic Auto-Calibration (HTTPS only)** | Sync | Uses `getUserMedia` to hear host test chirp and compute exact BT + speaker delay automatically. | **Advanced / Future** | High | One-time 3 s burst | `cert-manager`, `receiver-calibration` |
| **Optional Native Companion Receiver App** | Mobile | Eliminates iOS lock-screen WebKit suspension and enables UDP/QUIC + native `AVAudioSession` / AAudio. | **Advanced / Future** | High | Lower mobile battery/latency | `shared-protocol`, native iOS/Android |

---

## 7. Research Methodology

### 7.1 Investigation Protocol

All architectural decisions in this specification were validated on **`2026-12-12`** following a strict evidence hierarchy:
1. **Primary Standards & Official Specifications:** W3C Web Audio API, W3C Audio Session API, W3C Media Session API, WHATWG Secure Contexts / WebSockets, IETF RFC 6716 (Opus), RFC 6455 (WebSocket), RFC 6762 (mDNS), RFC 6763 (DNS-SD), and RFC 5905 (NTP 4-timestamp clock offset math).
2. **Official Vendor Documentation:** MDN Web Docs, Chrome Developers / Chrome Platform Status (Local Network Access rollout M142–M147), WebKit / Apple Developer documentation (Local Network Privacy, `OSStatus -9807`, iOS `WKWebView` engine mandate), Microsoft Learn (WASAPI loopback & `AUDCLNT_E_DEVICE_INVALIDATED`), and Apple Core Audio (`AudioHardwareCreateProcessTap`).
3. **Ecosystem & Reference Architecture Verification:** Official documentation and repositories for `Tauri v2`, `Axum 0.8`, `Tokio`, `cpal`, `wasapi`, `opus-codec` (`libopus` 1.5.x), `wasm-audio-decoders` (`opus-decoder`), `mdns-sd`, `getifaddrs`, and `Snapcast` (clock sync, median filtering, and continuous resampling).

### 7.2 Epistemic Tagging Rules

- **Verified by Specification/Documentation:** API availability, `[SecureContext]` IDL annotations, RFC protocol behavior, and vendor-documented constraints.
- **Requires Hardware-in-the-Loop POC:** Platform-specific runtime behaviors that documentation leaves ambiguous or version-dependent (e.g., exact iOS Safari plain-HTTP `createMediaStreamDestination()` + `<audio>` lock-screen survival duration, OEM-specific Android mDNS `.local` resolution, and real-world Bluetooth A2DP codec variance). Dedicated POC experiments are defined in **Section 28 (Milestone 0)**.

---

## 8. Technical Constraints and Findings

Every critical constraint question from Section 6.2 of the project requirements is answered explicitly below.

### Q1. Can iOS Safari connect to a locally hosted HTTP website over Wi-Fi without internet?
- **Technical Answer:** **Yes.** iOS Safari directly loads and renders plain `http://<LAN-IP>:<PORT>` URLs (e.g., `http://192.168.1.42:8765`) on the local Wi-Fi subnet without any WAN/internet connectivity, provided the host firewall allows inbound TCP on `<PORT>` and router AP/client isolation is disabled.
- **Official Documentation:** Apple HTTP/HTTPS URL loading & WebKit networking; iOS Local Network Privacy (`TN3179` / Apple Developer docs).
- **Browser/OS Limitations:** iOS treats plain HTTP LAN origins as **non-secure contexts** (`window.isSecureContext === false`). Safari may show a subtle `"Not Secure"` indicator in the address bar (not a blocking interstitial). If the user has iOS Wi-Fi Assist enabled and the Wi-Fi network has *no internet*, iOS may warn *"No Internet Connection"*—the user must tap *"Keep Trying Wi-Fi"* / *"Use Without Internet"* rather than falling back to cellular data, otherwise requests to `192.168.x.x` route out over cellular and fail.
- **Practical Implications:** Plain HTTP LAN works out-of-the-box with zero certificate installation, making it viable for zero-friction guest onboarding, but the receiver must avoid `[SecureContext]`-only Web APIs.
- **Recommended Workaround:** Display a concise pre-flight tip on the host UI ("If iOS asks 'Use Without Internet', tap Keep Using Wi-Fi; disable VPNs on phones") and build the entire MVP receiver around non-secure-context APIs.
- **MVP vs. Future Impact:** **Critical for MVP.**

### Q2. Can Android Chrome do the same?
- **Technical Answer:** **Yes.** Android Chrome connects cleanly to `http://<LAN-IP>:<PORT>` over offline Wi-Fi.
- **Official Documentation:** MDN Secure Contexts / Chrome Private Network & Local Network Access documentation (`developer.chrome.com`).
- **Browser/OS Limitations:** Like iOS, Android phones connected to an offline Wi-Fi router display *"Connected without internet"*. Android 10+ often pops a notification asking *"This network has no internet access. Stay connected?"* — if not tapped *"Yes"*, Android may keep mobile data active for routing and fail to reach private RFC 1918 LAN IPs. Additionally, plain HTTP origins on Android Chrome cannot trigger `ServiceWorker` registration or `beforeinstallprompt` PWA installation.
- **Practical Implications:** Guests using cellular data alongside offline Wi-Fi may experience timeouts until they confirm staying on Wi-Fi (or toggle mobile data off).
- **Recommended Workaround:** Detect fetch timeout on initial QR landing and show a clear diagnostic banner (*"Connected to offline Wi-Fi? Confirm 'Stay connected' or temporarily pause mobile data"*).
- **MVP vs. Future Impact:** **Critical for MVP.**

### Q3. Can a website hosted at a private IPv4 address use WebSocket connections successfully?
- **Technical Answer:** **Yes.** A web page served from `http://<LAN-IP>:<PORT>` can open a `ws://<LAN-IP>:<PORT>/ws` WebSocket to the same origin (or same `local` address space) in both iOS Safari and Android Chrome.
- **Official Documentation:** WHATWG WebSockets Standard; MDN WebSocket API; Chrome Local Network Access spec.
- **Browser/OS Limitations:** Mixed-content rules forbid opening `ws://` from an `https://` page, and forbid opening `wss://` to an untrusted self-signed cert on iOS Safari (`OSStatus Error -9807`). Therefore, HTTP page -> `ws://` WebSocket MUST match schemes.
- **Practical Implications:** Same-origin `http://` + `ws://` is completely seamless on LANs.
- **Recommended Workaround:** Dynamically derive the WebSocket scheme and host from `window.location` (`const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';`).
- **MVP vs. Future Impact:** **Critical for MVP.**

### Q4. What are the current Local Network Access (LNA) permission requirements in Chrome?
- **Technical Answer:** Chrome rolled out **Local Network Access (LNA)** across **Chrome 142** (late 2025, gating cross-space HTTP requests), **Chrome 145** (splitting into `local-network` and `loopback-network` permissions), and **Chrome 147** (early 2026, extending LNA restrictions to `ws://`/`wss://` WebSockets and WebTransport). LNA evaluates an address-space lattice (`Public -> Local -> Loopback`) and blocks/prompts only when a **less private** origin (e.g., `https://example.com`) initiates requests to a **more private** space (`192.168.x.x` or `localhost`). Furthermore, LNA permission prompts themselves require a `[SecureContext]`.
- **Official Documentation:** Chrome Platform Status (`Local Network Access`), Chrome Developers LNA blog & specification (`wicg.github.io/local-network-access`).
- **Browser/OS Limitations:** If a frontend were hosted on a public domain (or insecure `http://public.example`) and tried to connect to `ws://192.168.1.50`, Chrome 147+ would either prompt via LNA or outright block an insecure public page from accessing LAN WebSockets.
- **Practical Implications:** Because our desktop server hosts **both** the receiver website and the WebSocket endpoint on the **same `local` IP origin** (`http://192.168.x.x:PORT` -> `ws://192.168.x.x:PORT`), the request stays strictly within `local -> local` and **does not trigger cross-space LNA blocks**.
- **Recommended Workaround:** Keep 100% same-origin hosting on the desktop Axum server. Never host the receiver UI on an external domain or different address space.
- **MVP vs. Future Impact:** **Critical for MVP** (validates our embedded local server design).

### Q5. Are there equivalent permission restrictions in Safari?
- **Technical Answer:** Safari (WebKit) does **not** implement Chromium's per-origin JavaScript LNA permission prompt (`navigator.permissions.query({ name: 'local-network' })`). Instead, Apple enforces **OS-level Local Network Privacy** (since iOS 14) per native browser application (`NSLocalNetworkUsageDescription`).
- **Official Documentation:** Apple Developer Technical Note TN3179 ("Understanding local network privacy"); WebKit mixed-content guidelines.
- **Browser/OS Limitations:** All third-party browsers on iOS (Chrome, Firefox, Edge) are mandated by Apple to use `WKWebView`. When a user scans a QR code and opens it in Chrome on iOS for the first time, iOS shows a system dialog: *"Chrome would like to find and connect to devices on your local network"*. If the user taps **Don't Allow**, all connections to `192.168.x.x` fail with opaque network errors. Safari itself has implicit system privileges for top-level navigation to local IPs, though mixed-content blocks apply if an HTTPS page tries to access `http://` or `ws://` LAN endpoints.
- **Practical Implications:** Same-origin `http://` in iOS Safari works without prompts; third-party iOS browsers require the user to have allowed Local Network access in iOS Settings.
- **Recommended Workaround:** Recommend Safari as the primary iOS target in QR scan instructions (iOS Camera opens Safari by default) and provide clear troubleshooting text for iOS Settings -> Privacy & Security -> Local Network if using Chrome on iOS.
- **MVP vs. Future Impact:** **Critical for MVP.**

### Q6. Does `AudioWorklet` require a secure context?
- **Technical Answer:** **Yes, strictly.** `BaseAudioContext.audioWorklet` and `AudioWorkletNode` are marked `[SecureContext]` in the W3C Web Audio API specification. On `http://192.168.x.x:PORT`, `window.isSecureContext` is `false` and `audioCtx.audioWorklet` is `undefined`.
- **Official Documentation:** MDN `BaseAudioContext.audioWorklet` (`developer.mozilla.org/en-US/docs/Web/API/BaseAudioContext/audioWorklet`); W3C Web Audio API Spec.
- **Browser/OS Limitations:** Only `https://`, `http://localhost`, and `http://127.0.0.1` qualify as Secure Contexts. Remote mobile phones accessing the desktop's LAN IP over plain HTTP cannot instantiate `AudioWorkletNode`.
- **Practical Implications:** Relying solely on `AudioWorklet` in the MVP would completely break the plain-HTTP zero-friction onboarding requirement!
- **Recommended Workaround:** Use **`AudioBufferSourceNode` Look-Ahead Scheduling** (which does NOT require `[SecureContext]`) as the default plain-HTTP playback backend, and progressively upgrade to `AudioWorkletNode` only when `window.isSecureContext && audioCtx.audioWorklet` is truthy (optional HTTPS mode).
- **MVP vs. Future Impact:** **Critical architectural pivot for MVP.**

### Q7. Can Web Audio decode and play Opus in all target browsers?
- **Technical Answer:** **Not reliably via native `decodeAudioData()` or `WebCodecs`.** While Android Chrome natively decodes Opus across WebM/Ogg/ISOBMFF containers, **iOS Safari** exhibits fragmented and version-dependent `BaseAudioContext.decodeAudioData()` behavior for Opus (frequently rejecting raw Opus frames or specific WebM/Ogg encapsulations). Meanwhile, `WebCodecs.AudioDecoder` (which supports `"opus"`) is `[SecureContext]`-only and thus **unavailable on plain HTTP LAN**.
- **Official Documentation:** MDN `BaseAudioContext.decodeAudioData()`, MDN `AudioDecoder` (`[SecureContext]`), WebKit media format documentation.
- **Browser/OS Limitations:** Native `AudioContext.decodeAudioData()` expects complete container-wrapped audio files (not raw RFC 6716 Opus frames) and fails inconsistently across Safari iOS versions for Ogg/WebM Opus.
- **Practical Implications:** Using native `decodeAudioData()` or `WebCodecs` for raw Opus frames would fail on iOS Safari or fail on plain HTTP.
- **Recommended Workaround:** Decode raw Opus frames deterministically using **WebAssembly `libopus`** (`opus-decoder` from `wasm-audio-decoders`) inside a **Web Worker**, producing `Float32Array` PCM buffers that feed `AudioBuffer` directly.
- **MVP vs. Future Impact:** **Critical for MVP.**

### Q8. If not, what is the best WASM-based alternative?
- **Technical Answer:** **`opus-decoder` (from `wasm-audio-decoders`)**, which compiles reference C `libopus` into a compact WebAssembly module (~100–150 KB) capable of decoding raw RFC 6716 Opus frames directly into planar `Float32Array` PCM channels—with built-in Web Worker support and **no `[SecureContext]` requirement**.
- **Official Documentation:** `wasm-audio-decoders` / `opus-decoder` documentation; MDN `WebAssembly` and `Web Workers API` (neither requires SecureContext).
- **Browser/OS Limitations:** Runs cleanly in Web Workers on iOS Safari and Android Chrome over plain HTTP.Note: `SharedArrayBuffer` requires COOP/COEP + `[SecureContext]`, so the plain-HTTP worker MUST communicate with the main thread via standard `postMessage` using **`Transferable` `ArrayBuffer`s** (zero-copy ownership transfer, zero `SharedArrayBuffer` dependency).
- **Practical Implications:** Guarantees bit-exact identical decoding across iOS, Android, and desktop browsers, supports Opus PLC (Packet Loss Concealment) by calling `decodeFrame` / PLC on missing sequence numbers, and keeps decoding off the main UI thread.
- **Recommended Workaround:** Self-host the `opus-decoder` JS + `.wasm` bundle inside the Rust binary via `rust-embed`.
- **MVP vs. Future Impact:** **Critical for MVP.**

### Q9. Can the receiver continue playing audio when the screen is locked?
- **Technical Answer:** **Partially, with major platform divergence.** On **Android Chrome**, an active `AudioContext` playing audio via user gesture generally continues playing when the screen is locked or tab is backgrounded (though aggressive OEM battery savers like Xiaomi MIUI / Samsung OneUI may throttle background tabs after minutes unless battery optimization is exempted or a foreground media notification via `navigator.mediaSession` is active). On **iOS Safari**, pure `AudioContext` playback is treated as ambient/page audio and is **suspended shortly after screen lock or app switch**.
- **Official Documentation:** WebKit media & power management behavior; MDN `MediaSession API`; W3C `AudioSession API`.
- **Browser/OS Limitations:** The W3C `navigator.audioSession.type = 'playback'` API (supported in iOS 16.4+) is annotated `[Exposed=Window, SecureContext]`, making it **unavailable on plain HTTP LAN**. Without `audioSession` or an active `HTMLMediaElement` (`<audio>`), WebKit suspends Web Audio on lock screen and silences it when the iPhone hardware Ring/Silent switch is toggled on.
- **Practical Implications:** On plain HTTP iOS Safari, lock-screen playback cannot be guaranteed indefinitely without an `<audio>` element anchor, and even with an `<audio>` anchor, WebKit may freeze JS timers/WebSockets in some iOS versions when locked.
- **Recommended Workaround:**
  1. **MVP Plain HTTP:** Anchor the audio session with a user-gesture-triggered looping silent `<audio>` element + `navigator.mediaSession` metadata/action handlers, and test the `createMediaStreamDestination() -> <audio>.srcObject` bridge in **POC-3 (Milestone 0)**. Also provide a prominent *"Keep Screen Dimmed / Active"* mode in the UI (and explain iOS silent-switch / screen-lock caveats honestly).
  2. **Post-MVP HTTPS:** Enable `navigator.audioSession.type = 'playback'` and `navigator.wakeLock.request('screen')`.
- **MVP vs. Future Impact:** **Affects MVP UX & documentation; full OS background guarantee requires HTTPS or Future Native App.**

### Q10. What happens when iOS suspends the browser tab?
- **Technical Answer:** When iOS Safari or a standalone Home Screen Web Clip suspends a backgrounded tab, WebKit freezes JavaScript event loops (`setTimeout`, `requestAnimationFrame`, Web Worker ticks), suspends `AudioContext`, and tears down or stalls active `WebSocket` TCP connections within seconds.
- **Official Documentation:** Apple WebKit Page Lifecycle / Background Execution policies; MDN Page Visibility API (`visibilitychange`).
- **Browser/OS Limitations:** Frozen tabs miss incoming WebSocket frames and heartbeat pings, causing the desktop host to mark the client disconnected after the heartbeat timeout (`10 s`), and leaving stale scheduled buffers in the browser when unlocked.
- **Practical Implications:** Returning to the foreground without recovery logic leaves the UI dead or playing stale buffered audio out of sync.
- **Recommended Workaround:** Listen to `document.addEventListener('visibilitychange', ...)` and `audioCtx.onstatechange`. On foreground resume (`visible`), immediately check `ws.readyState`, reconnect if closed, flush stale audio queues, call `audioCtx.resume()` on tap/auto if allowed, and run an immediate 10-ping SNTP fast-resync burst.
- **MVP vs. Future Impact:** **Critical for MVP.**

### Q11. Can a Home Screen web app improve background playback?
- **Technical Answer:** **On Android Chrome, yes (over HTTPS). On iOS Safari, NO—and over plain HTTP it can actually be worse.** In iOS `display: standalone` mode (Home Screen Web Clips), WebKit historically enforces **more aggressive** background WebSocket and JS process suspension than regular Safari tabs.
- **Official Documentation:** WebKit standalone web app lifecycle reports; Google Developers WebAPK / PWA documentation.
- **Browser/OS Limitations:** On iOS, adding a plain HTTP site via `<meta name="apple-mobile-web-app-capable" content="yes">` only creates a legacy Web Clip without Service Workers; switching away from a standalone Web Clip freezes its WebSocket rapidly unless anchored by a native `<audio>` media playback session. On Android Chrome, installing a true WebAPK PWA requires **HTTPS** (unavailable on plain HTTP LAN).
- **Practical Implications:** Do **not** instruct users to "Add to Home Screen" on plain HTTP iOS thinking it will fix background playback—it will likely worsen stability.
- **Recommended Workaround:** Keep the MVP receiver running in standard mobile Safari / Chrome tabs. Reserve "Install App (PWA)" prompts strictly for Post-MVP HTTPS mode on Android Chrome.
- **MVP vs. Future Impact:** **Affects MVP UX guidance (prevents counter-productive instructions).**

### Q12. Does a PWA require HTTPS for the features we actually need?
- **Technical Answer:** **Yes for PWA installation, Service Workers, `WakeLock`, and `AudioSession`; No for core audio streaming MVP.** The MVP's actual runtime needs—`HTML/CSS/JS`, `WebAssembly`, `Web Worker`, `WebSocket (ws://)`, `AudioContext` + `AudioBufferSourceNode` + `GainNode`, and `<audio>`—all work without HTTPS or a Service Worker.
- **Official Documentation:** MDN Progressive Web Apps; MDN `ServiceWorkerContainer` (`[SecureContext]`); web.dev Installable PWAs.
- **Browser/OS Limitations:** Without HTTPS, offline asset caching via Service Worker is unavailable—which is completely unnecessary here because the desktop Axum server *already* resides on the LAN and serves assets locally in `< 5 ms`.
- **Practical Implications:** We do not need a Service Worker or PWA install for MVP functionality.
- **Recommended Workaround:** Ship a clean, responsive SPA served directly by the desktop host; gate Service Worker / Manifest install registration behind `if (window.isSecureContext && 'serviceWorker' in navigator)`.
- **MVP vs. Future Impact:** **Simplifies MVP significantly.**

### Q13. Can a locally hosted HTTP application be installed as a PWA?
- **Technical Answer:** **No on Android Chrome; only as a legacy "Web Clip" bookmark on iOS Safari.** Android Chrome strictly mandates HTTPS (except `localhost` / `127.0.0.1`) plus a valid `manifest.json` and registered `ServiceWorker` to fire `beforeinstallprompt` and compile a WebAPK. On plain HTTP `192.168.x.x`, Android Chrome only offers *"Add to Home screen"* as a browser shortcut, not an installed PWA.
- **Official Documentation:** web.dev PWA Install Criteria; MDN Making PWAs installable; Apple Safari Web Content Guide (`apple-mobile-web-app-capable`).
- **Browser/OS Limitations:** Strict browser enforcement; cannot be bypassed without HTTPS + trusted CA.
- **Practical Implications:** Any claim that users can install a true PWA from `http://192.168.x.x` is false.
- **Recommended Workaround:** Operate as a zero-install instant web app in the mobile browser for MVP; enable true Android WebAPK installation only when Optional Local-CA HTTPS Mode is enabled.
- **MVP vs. Future Impact:** **Confirmed non-blocker for MVP (browser tab is better UX anyway).**

### Q14. What are the practical limitations of local HTTPS certificates?
- **Technical Answer:** Public CAs (Let's Encrypt, DigiCert) will **not** issue certificates for RFC 1918 private IPs (`192.168.x.x`) or `.local` mDNS hostnames, and ACME DNS-01 requires internet + a public domain. A self-signed server certificate fails on **iOS Safari** for WebSockets (`wss://` fails with `OSStatus Error -9807` even after clicking "Visit This Website" on the HTML page) and triggers scary red security warnings on **Android Chrome**. Making local HTTPS work cleanly requires generating a custom Root CA (like `mkcert`), serving `rootCA.pem` to every guest's phone, and forcing every guest through multi-step OS security menus (*iOS: Download Profile -> Settings -> Profile Downloaded -> Install -> General -> About -> Certificate Trust Settings -> Toggle Full Trust*; *Android: Settings -> Security -> Encryption & Credentials -> Install CA Certificate*).
- **Official Documentation:** Apple Support ("Trust manually installed certificate profiles in iOS"); `mkcert` documentation; WebKit `OSStatus -9807` WebSocket TLS handling.
- **Browser/OS Limitations:** Both Apple and Google intentionally make installing custom Root CAs tedious to prevent MITM malware. Furthermore, if the desktop's DHCP LAN IP changes, any IP-bound leaf certificate becomes invalid unless regenerated with updated Subject Alternative Names (SANs).
- **Practical Implications:** Mandating HTTPS in the MVP would destroy the 10-second QR-scan-to-listen user experience and cause mass abandonment in casual group settings.
- **Recommended Workaround:** Use **Plain HTTP (`http://` + `ws://`) as the default MVP mode**. Offer **Local Root CA HTTPS** strictly as an optional Post-MVP "Home Theater / Advanced Mode" for recurring household devices where a 1-time CA install is worthwhile.
- **MVP vs. Future Impact:** **Determines core transport/hosting architecture for MVP.**

### Q15. Can WebRTC operate entirely over a LAN without internet-based STUN or TURN?
- **Technical Answer:** **Protocol-wise yes (over HTTPS), practically unsuitable for our plain-HTTP MVP.** Passing `{ iceServers: [] }` to `RTCPeerConnection` restricts ICE gathering to local host candidates without touching external STUN/TURN servers. However, **`RTCPeerConnection` requires a `[SecureContext]` (HTTPS)** on non-localhost origins, and browsers obfuscate local private IPs behind **mDNS `.local` ICE candidates** unless `getUserMedia` mic permission is granted. If mDNS is blocked or fails on Android/corporate Wi-Fi, ICE fails without host IP candidates. Additionally, WebRTC imposes heavy DTLS/SRTP/ICE state machinery per peer on the Rust host and gives the receiver browser **zero direct control** over WebRTC's internal NetEQ jitter buffer for tight multi-device group synchronization!
- **Official Documentation:** MDN `RTCPeerConnection` (`[SecureContext]`), IETF RFC 8445 (ICE), W3C WebRTC Local IP Obfuscation (mDNS ICE candidates).
- **Browser/OS Limitations:** Blocked on plain HTTP `192.168.x.x`; mDNS ICE failures on Android/restricted Wi-Fi; opaque receiver playout delay makes multi-phone synchronized movie watching harder than explicit timestamped frames.
- **Practical Implications:** WebRTC is disqualified for MVP both by `[SecureContext]` and by loss of deterministic group synchronization control.
- **Recommended Workaround:** Use same-origin **WebSockets (`ws://`) with `TCP_NODELAY = true`**, binary Opus frames, and explicit application-level SNTP timestamps + receiver buffer control. Re-evaluate WebRTC DataChannels/MediaTracks only if Optional HTTPS Mode is enabled in Future releases.
- **MVP vs. Future Impact:** **Disqualifies WebRTC for MVP; WebSockets selected.**

### Q16. How should the desktop discover its IP address?
- **Technical Answer:** Enumerate all active network interfaces explicitly via the OS interface table (**`getifaddrs` crate** on Windows/macOS/Linux), rather than relying on the naive UDP `connect("8.8.8.8:80")` routing trick.
- **Official Documentation:** `getifaddrs` Rust crate (`docs.rs/getifaddrs`), `local-ip-address` crate, Windows `GetAdaptersAddresses` API.
- **Browser/OS Limitations:** When internet is disconnected or a VPN is active, `UdpSocket::connect("8.8.8.8:80")` either fails with `ENETUNREACH` (if no default gateway exists on an isolated offline router) or returns the **VPN tunnel IP** instead of the physical Wi-Fi/Ethernet LAN IP.
- **Practical Implications:** Naive IP discovery breaks in offline environments and developer machines running WSL2, Docker Desktop, Hyper-V, or VPNs.
- **Recommended Workaround:** Query `getifaddrs()`, filter for `UP` + `!LOOPBACK` + IPv4 private/link-usable addresses (`192.168.0.0/16`, `10.0.0.0/8`, `172.16.0.0/12`), reject APIPA (`169.254.0.0/16`), score/rank interfaces by physical adapter heuristics (Ethernet > Wi-Fi > unknown; blacklist `vethernet`, `docker`, `veth`, `br-`, `tun`, `tap`, `wg`, `vmnet`, `virtualbox`, `tailscale`, `zerotier`), and expose a manual NIC dropdown in the desktop UI.
- **MVP vs. Future Impact:** **Critical for MVP.**

### Q17. How can the system handle multiple network interfaces?
- **Technical Answer:** Bind the Axum HTTP/WebSocket listener to `0.0.0.0:<PORT>` (or dual-stack `[::]:<PORT>` where configured) so connections arriving on any active LAN NIC are accepted, while allowing the host user to select *which* ranked physical interface IP is encoded into the displayed QR code—plus monitoring interface changes via periodic/OS-event polling.
- **Official Documentation:** Tokio `TcpListener`, Rust `std::net::SocketAddr`, Windows `NotifyIpInterfaceChange`.
- **Browser/OS Limitations:** Mobile clients must be on the same subnet/broadcast domain as the chosen NIC IP. Binding to `0.0.0.0` triggers Windows Defender Firewall's "Allow access on Private/Public networks" prompt on first launch.
- **Practical Implications:** Dual-homed PCs (e.g., Ethernet to router + Wi-Fi hotspot or WSL virtual switch) can cleanly serve phones without manual config files, and recover automatically if the user switches from Wi-Fi to Ethernet.
- **Recommended Workaround:** Implement an `InterfaceRanker` with a live dropdown in the Tauri host bar; if the currently advertised IP disappears or changes (DHCP renewal), auto-update the QR code and emit a host warning.
- **MVP vs. Future Impact:** **Critical for MVP.**

### Q18. Can mDNS work reliably across Windows, iOS, and Android?
- **Technical Answer:** **High reliability on iOS and Windows 10/11; variable/unreliable on Android.** Apple iOS uses native Bonjour across Safari/WebKit (`High`). Windows 10 (1703+) and Windows 11 include native mDNS responders/clients (`High`, provided the network profile is *Private* and UDP 5353 is permitted). Android historically lacked `.local` browser resolution (`DNS_PROBE_FINISHED_NXDOMAIN`), and even though recent Android builds added system mDNS support, real-world Chrome resolution of `.local` URLs remains inconsistent across OEMs and Android versions.
- **Official Documentation:** IETF RFC 6762 (mDNS), RFC 6763 (DNS-SD), `mdns-sd` crate, Android `NsdManager` / Chromium bug reports on `.local` resolution.
- **Browser/OS Limitations:** Multicast UDP 5353 is also dropped by enterprise VLANs, guest Wi-Fi, and router AP/Client isolation.
- **Practical Implications:** Relying on `http://mypc.local:8765` inside the primary QR code will fail for a significant fraction of Android guests.
- **Recommended Workaround:** Always encode the **direct IPv4 LAN address** (`http://192.168.x.x:8765`) in the primary QR code for 100% Android/iOS compatibility, and run `mdns-sd` bound to the physical NIC strictly as an optional Post-MVP companion bookmark URL (`mdas-host.local`).
- **MVP vs. Future Impact:** **Critical architectural decision for MVP pairing.**

### Q19. What happens when the router enables client isolation (AP Isolation / Guest Mode)?
- **Technical Answer:** **Direct desktop-to-phone LAN traffic is completely blocked at Layer 2 by the Wi-Fi Access Point.** Neither HTTP, WebSocket, nor mDNS packets can pass between two wireless clients (or between wired LAN and Guest Wi-Fi) when AP/Client Isolation is active.
- **Official Documentation:** IEEE 802.11 / Wi-Fi router AP Isolation & Guest Network specifications.
- **Browser/OS Limitations:** This is enforced in router/AP firmware before packets reach the OS network stack; **no software protocol (WebSocket, WebRTC, UDP, HTTP, or native app) can bypass Layer-2 AP isolation locally without an external internet relay**, which violates our Zero-Internet constraint.
- **Practical Implications:** Common in hotels, universities, cafes, and home "Guest" SSIDs. Guests will scan the QR code and see `ERR_CONNECTION_TIMED_OUT`.
- **Recommended Workaround:** Document AP Isolation clearly in host diagnostics; detect "0 inbound HTTP hits after QR displayed" or offer a **Windows Mobile Hotspot** fallback guide (turning the Windows laptop/desktop into a local Wi-Fi AP where phones connect directly to the Windows host without router isolation).
- **MVP vs. Future Impact:** **Critical diagnostic & user-guidance requirement for MVP.**

### Q20. What is the most efficient one-to-many audio distribution mechanism?
- **Technical Answer:** **Single-encode on the audio/encoder thread -> zero-copy shared `bytes::Bytes` frame -> fan-out via bounded per-client `tokio::sync::mpsc` channels to `axum::extract::ws::Message::Binary` sockets configured with `TCP_NODELAY = true`.**
- **Official Documentation:** Tokio `tokio::sync::mpsc` & `broadcast`, `bytes::Bytes` (`docs.rs/bytes`), `socket2` / Tokio `TcpStream::set_nodelay(true)`.
- **Browser/OS Limitations:** IP Multicast (`224.0.0.0/4`) and raw UDP sockets are completely inaccessible from standard web browsers. WebRTC SFU adds redundant per-peer DTLS/SRTP encryption and ICE state overhead.
- **Practical Implications:** Encoding Opus once (`~1–2%` of 1 core) and cloning an `Arc`-backed `bytes::Bytes` pointer (8-byte atomic refcount increment, zero payload memory copy) to `N` WebSocket writer tasks scales effortlessly to 20–50 receivers in Rust. Per-client bounded queues (`capacity = 12` frames = 240 ms) with **drop-oldest** eviction guarantee that one receiver walking out of Wi-Fi range never causes head-of-line memory growth or stalls other listeners.
- **Recommended Workaround:** Combine `TCP_NODELAY = true` (disables Nagle's algorithm so 20 ms ~320-byte Opus frames leave immediately without 40–200 ms coalescing delay) with drop-oldest overflow handling.
- **MVP vs. Future Impact:** **Core MVP distribution engine.**

---

## 9. Browser and Platform Compatibility

Status taxonomy used below:
- **Fully supported**: Works natively in the stated mode per current specs/docs.
- **Supported with limitations**: Works with documented quirks, fallbacks, or non-guaranteed OS limits.
- **Requires user interaction**: Must execute inside a direct user gesture (`click` / `touchend` handler).
- **Requires HTTPS**: Annotated `[SecureContext]`; unavailable on `http://<LAN-IP>`.
- **Unsupported**: Not supported on the platform/mode.
- **Requires native implementation**: Impossible within browser sandbox; needs native iOS/Android app.

| API / Capability | iOS Safari (Tab, Plain HTTP) | iOS Home Screen Web Clip (Plain HTTP) | Android Chrome (Tab, Plain HTTP) | Android Installed PWA (Requires HTTPS) | iOS Chrome / Firefox (`WKWebView`, Plain HTTP) | Verification Status |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **Load `http://<LAN-IP>:<PORT>` Offline** | Fully supported | Fully supported | Fully supported | Requires HTTPS (WebAPK) | Supported with limitations (requires OS Local Network permission) | Verified (Docs) |
| **Same-Origin WebSocket (`ws://`)** | Fully supported | Supported with limitations (aggressive background kill) | Fully supported | Requires HTTPS (`wss://`) | Supported with limitations (OS Local Network permission) | Verified (Docs) |
| **WebAssembly (`opus-decoder.wasm`)** | Fully supported | Fully supported | Fully supported | Fully supported | Fully supported | Verified (Docs) |
| **Web Worker + Transferable `ArrayBuffer`** | Fully supported | Fully supported | Fully supported | Fully supported | Fully supported | Verified (Docs) |
| **`AudioContext` & `AudioBufferSourceNode`** | Requires user interaction (max 4 contexts/page) | Requires user interaction | Requires user interaction | Requires user interaction | Requires user interaction | Verified (Docs) |
| **`AudioBufferSourceNode.playbackRate`** | Fully supported | Fully supported | Fully supported | Fully supported | Fully supported | Verified (Docs) |
| **`AudioContext.getOutputTimestamp()`** | Supported with limitations (verify jitter/granularity on iOS) | Supported with limitations | Fully supported | Fully supported | Supported with limitations | Verified + **POC-1** |
| **`AudioContext.outputLatency` (BT A2DP)** | Supported with limitations (often `0` or omits BT A2DP delay) | Supported with limitations | Supported with limitations (reports OS stream delay on Chrome 102+) | Supported with limitations | Supported with limitations | Verified + **POC-2** |
| **`AudioContext.audioWorklet`** | Requires HTTPS (`[SecureContext]`) | Requires HTTPS | Requires HTTPS | Fully supported (HTTPS) | Requires HTTPS | Verified (Spec) |
| **`WebCodecs` (`AudioDecoder`)** | Requires HTTPS (`[SecureContext]`) | Requires HTTPS | Requires HTTPS | Fully supported (HTTPS) | Requires HTTPS | Verified (Spec) |
| **`RTCPeerConnection` (WebRTC)** | Requires HTTPS (`[SecureContext]`) | Requires HTTPS | Requires HTTPS | Fully supported (HTTPS) | Requires HTTPS | Verified (Spec) |
| **`WebTransport` (QUIC/HTTP3)** | Requires HTTPS (`[SecureContext]`) | Requires HTTPS | Requires HTTPS | Fully supported (HTTPS) | Requires HTTPS | Verified (Spec) |
| **`navigator.audioSession` (`'playback'`)** | Requires HTTPS (`[SecureContext]`, iOS 16.4+) | Requires HTTPS | Unsupported (WebKit-led API) | Unsupported | Requires HTTPS | Verified (W3C IDL) |
| **`navigator.mediaSession`** | Supported with limitations | Supported with limitations | Fully supported | Fully supported | Supported with limitations | Verified (Docs) |
| **`navigator.wakeLock` (Screen Wake Lock)** | Requires HTTPS (`[SecureContext]`) | Requires HTTPS | Requires HTTPS | Fully supported (HTTPS) | Requires HTTPS | Verified (Spec) |
| **Native `decodeAudioData()` for Opus** | Supported with limitations (unreliable for raw/WebM Opus) | Supported with limitations | Fully supported | Fully supported | Supported with limitations | Verified (Docs) |
| **Background / Lock-Screen Audio Playback** | Supported with limitations (requires `<audio>` anchor; JS/WS may suspend on lock) | Supported with limitations (stricter suspension in standalone) | Supported with limitations (works until OEM battery kill) | Supported with limitations (best Android stability) | Supported with limitations | Verified + **POC-3** |
| **mDNS `.local` Hostname Resolution** | Fully supported (Bonjour) | Fully supported | Supported with limitations (inconsistent across OEMs) | Supported with limitations | Fully supported | Verified (Docs) |
| **Automatic Bluetooth A2DP Output** | Fully supported (OS-routed) | Fully supported (OS-routed) | Fully supported (OS-routed) | Fully supported (OS-routed) | Fully supported (OS-routed) | Verified (OS) |
| **Guaranteed Uncalibrated Sync (`< 10 ms`) Across Arbitrary BT** | Requires native implementation / calibration | Requires native implementation / calibration | Requires native implementation / calibration | Requires native implementation / calibration | Requires native implementation / calibration | Verified (Physics/OS) |

---

## 10. Alternatives Analysis

Every major architectural component is evaluated across 12 standardized engineering criteria before ratification.

### 10.1 Desktop Framework

- **Alternatives Considered:** Tauri v2 (Rust + OS WebView2/WKWebView), Electron (Node.js + Chromium), Pure Rust GUI (`iced` / `egui`), Headless CLI/Tray Daemon + Browser Admin UI.
- **Rejected:** **Electron** bundles a full Chromium runtime (~150+ MB binary, ~150–250 MB idle RAM) alongside a Node.js backend whose real-time audio/FFI story is weaker than Rust. **`iced`/`egui`** lacks mature native QR/accessibility/rapid UI polish compared to web CSS, while **Headless CLI** hurts consumer usability for Windows movie-night users.
- **Selected:** **Tauri v2** (Rust core + lightweight OS WebView2 host dashboard + system tray).
- **Trade-offs Accepted:** Requires WebView2 (pre-installed on Windows 10/11); slightly longer initial Rust compile times.

| Option | Performance | Latency | CPU Overhead | Memory Usage | Bandwidth | Cross-Platform | Complexity | Reliability | Security | Maintenance | Browser Support | Docs Maturity |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **Tauri v2 (Selected)** | High (Rust core) | Low | Very Low | Low (~40–80 MB) | N/A | Win/macOS/Linux | Medium | High | High (Rust memory safety) | High | N/A (Host WebView2) | High (v2 stable) |
| **Electron** | Medium (JS/Node) | Medium | Medium | High (~180+ MB) | N/A | Win/macOS/Linux | Low | High | Medium | High | N/A (Bundled Chromium) | Very High |
| **Pure Rust (`iced`/`egui`)** | Very High | Very Low | Minimal | Minimal (~20 MB) | N/A | Win/macOS/Linux | High (UI widgets) | High | High | Medium | N/A | Medium |
| **Headless Service + Web Admin** | Very High | Very Low | Minimal | Minimal (~15 MB) | N/A | Win/macOS/Linux | Low | High | Medium (local auth) | High | Any desktop browser | High |

---

### 10.2 System Audio Capture

- **Alternatives Considered:** Native OS Loopback (`wasapi` / `cpal` on Windows, Core Audio Process Taps on macOS 14.6+, PipeWire monitors on Linux), Third-party Virtual Audio Cables (VB-Cable / BlackHole), External FFmpeg/GStreamer subprocesses.
- **Rejected:** **Virtual Audio Drivers** require invasive kernel/driver installation and force users to manually reconfigure Windows/macOS audio routing. **FFmpeg subprocesses** add IPC serialization latency, fragile stdout parsing, and license/binary redistribution weight.
- **Selected:** **Native OS Loopback behind a Rust `AudioCaptureSource` trait**: `wasapi` crate (or `cpal` v0.17+/0.18+ WASAPI loopback) on Windows MVP, with `cpal` / `objc2-core-audio` (`AudioHardwareCreateProcessTap`) for macOS 14.6+ and `cpal-pipewire` / `pipewire-rs` for Linux.
- **Trade-offs Accepted:** Must explicitly handle Windows WASAPI silence stalls (0 packets emitted when idle) and `AUDCLNT_E_DEVICE_INVALIDATED` (`0x88890004`); macOS native tap requires macOS 14.2/14.6+ (`NSAudioCaptureUsageDescription`).

| Option | Performance | Latency | CPU Overhead | Memory Usage | Bandwidth | Cross-Platform | Complexity | Reliability | Security | Maintenance | Browser Support | Docs Maturity |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **Native OS Loopback Trait (Selected)** | Very High | Minimal (`5–10 ms`) | Minimal | Minimal | N/A | Win/macOS 14.6+/Linux | Medium–High | High (with recovery loop) | High (OS permissions) | High | N/A | High (MSDN/Apple/cpal) |
| **Virtual Audio Cable (VB-Cable/BlackHole)** | High | Low (`10–15 ms`) | Low | Low | N/A | Win/macOS | Low (code) / High (user) | Medium (routing confusion) | Medium | Low (3rd-party driver) | N/A | Medium |
| **FFmpeg Subprocess (`dshow`/`avfoundation`)** | Medium | Medium–High (`30–80 ms`) | Medium | Medium | N/A | Win/macOS/Linux | Low | Medium (process crashes) | Medium | Low | N/A | High |

---

### 10.3 Audio Encoding

- **Alternatives Considered:** Opus (RFC 6716 via `opus-codec` / `libopus` 1.5.x), Uncompressed PCM (16-bit / float32), AAC-LC, FLAC (lossless), MP3.
- **Rejected:** **Raw PCM** (48 kHz × 2 ch × 16-bit = **1,536 kbps** per listener) saturates 2.4 GHz Wi-Fi airtime past ~8–10 receivers (15.4 Mbps raw unicast + Wi-Fi retries). **AAC-LC** adds higher framing/encoder delay (~40–100 ms) and patent/licensing complexity. **FLAC** uses ~700–900 kbps with larger frame buffering. **MP3** has high algorithmic delay (~100+ ms) and poor low-latency framing.
- **Selected:** **Opus (RFC 6716)** via `opus-codec` (vendoring upstream `libopus` 1.5.x via `cmake`; `rusty-opus` as pure-Rust fallback; stagnant `audiopus` rejected). Default: 48 kHz Stereo, 20 ms frame, 128 kbps CVBR.
- **Trade-offs Accepted:** Lossy compression (transparent at 128 kbps stereo); requires `cmake` + MSVC C++ Build Tools on Windows CI to compile vendored `libopus` (mitigated via documented build toolchain or `rusty-opus`).

| Option | Performance | Latency | CPU Overhead | Memory Usage | Bandwidth (Stereo 48kHz) | Cross-Platform | Complexity | Reliability | Security | Maintenance | Browser Support | Docs Maturity |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **Opus (`libopus` 1.5.x) (Selected)** | Very High | Very Low (`12.5–26.5 ms`) | Low (`~1–2%` 1 core) | Minimal (`< 1 MB`) | **128 kbps** (64–192 configurable) | Universal | Low–Medium | Very High | High | Very High (Xiph/IETF) | Universal via WASM | Very High (RFC 6716) |
| **Raw PCM (16-bit)** | Highest (no encode) | Zero | Zero | Low | **1,536 kbps** (12× Opus) | Universal | Minimal | High | High | Trivial | Universal | High |
| **AAC-LC** | High | Medium–High (`40–100 ms`) | Low–Medium | Low | 128–256 kbps | Universal | High (licensing/FFI) | High | High | Medium | Native `<audio>` / MSE | High |
| **FLAC** | High | High (`40–100+ ms`) | Low | Low | ~700–950 kbps | Universal | Medium | High | High | Medium | Partial Safari/MSE | High |
| **MP3** | Medium | High (`100+ ms`) | Low | Low | 192–320 kbps | Universal | Medium | Medium | High | Legacy | Universal | High |

---

### 10.4 Audio Transport Protocol

- **Alternatives Considered:** Same-Origin WebSocket Binary Frames (`ws://` with `TCP_NODELAY`), WebRTC SRTP (`RTCPeerConnection`), WebTransport (`HTTP/3` QUIC datagrams), HTTP Chunked Audio / MSE, Raw UDP.
- **Rejected:** **Raw UDP** is impossible from browser JavaScript. **WebRTC** and **WebTransport** both strictly require `[SecureContext]` (HTTPS), failing on plain `http://192.168.x.x`; WebRTC also hides jitter buffer control behind opaque NetEQ pipelines and fails mDNS ICE on isolated Android/Wi-Fi networks. **HTTP Chunked / MSE** suffers multi-second browser pre-buffering (1–4 s) and lacks `MediaSource` support in iOS iPhone Safari (`ManagedMediaSource` still imposes buffer latency).
- **Selected:** **Same-Origin WebSocket (`ws://`) Binary Frames with `TCP_NODELAY = true`** (upgrading transparently to `wss://` when Optional HTTPS Mode is enabled).
- **Trade-offs Accepted:** TCP retransmission on packet loss can briefly induce head-of-line delay (~1–2 RTTs = 5–20 ms on healthy LAN), absorbed cleanly by the 150 ms receiver jitter buffer and bounded server-side drop-oldest queues.

| Option | Performance | Latency | CPU Overhead | Memory Usage | Bandwidth Overhead | Cross-Platform | Complexity | Reliability | Security | Maintenance | Browser Support | Docs Maturity |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **WebSocket Binary (`TCP_NODELAY`) (Selected)** | High | Low (`2–15 ms` LAN) | Low | Low | ~2–6 bytes WS header/frame | Universal | Low | Very High (same-origin) | Plain HTTP (`ws://`) or TLS (`wss://`) | Very High | **100% Plain HTTP & HTTPS** | Very High (RFC 6455) |
| **WebRTC (`RTCPeerConnection`)** | High | Very Low | Medium–High (DTLS/ICE) | Medium | ~12–20 bytes RTP/SRTP | Complex (mDNS ICE) | Very High | Medium (LAN ICE quirks) | Mandatory DTLS/SRTP | High | **Requires HTTPS** | High |
| **WebTransport (QUIC)** | Very High | Very Low (datagrams) | Medium (QUIC/TLS) | Medium | Low | Universal (modern) | High | Medium (UDP blocks) | Mandatory TLS 1.3 | Medium | **Requires HTTPS** | Medium |
| **HTTP Chunked / MSE** | Medium | Very High (`1–4 s`) | Low | Medium | HTTP headers | Poor on iOS iPhone | Medium | Medium | Plain HTTP or TLS | Medium | **No standard MSE on iOS Safari** | High |
| **Raw UDP Sockets** | Highest | Lowest | Minimal | Minimal | Minimal | Native only | Low | High | None by default | Low | **Unsupported in Browsers** | High |

---

### 10.5 One-to-Many Distribution

- **Alternatives Considered:** Single-Encode -> `bytes::Bytes` Fan-Out via Per-Client Bounded `mpsc` Channels, Per-Client Independent Encoding, Embedded WebRTC SFU, IP Multicast.
- **Rejected:** **Per-Client Encoding** multiplies desktop CPU by `N` listeners unnecessarily. **WebRTC SFU** requires HTTPS + per-peer SRTP encryption + heavy ICE/SDP signaling. **IP Multicast** is unsupported by browser APIs and frequently dropped/throttled on consumer Wi-Fi routers.
- **Selected:** **Single-Encode -> Zero-Copy `bytes::Bytes` Broadcast Fan-Out via Bounded Per-Client `tokio::sync::mpsc` (capacity = 12 frames) with Drop-Oldest Eviction**.
- **Trade-offs Accepted:** Unicast TCP traffic scales linearly with `N` (`N × 145 kbps`), though at `N ≤ 20–30` this remains well inside 5 GHz Wi-Fi capacity.

| Option | Performance | Latency | CPU Overhead | Memory Usage | Bandwidth | Cross-Platform | Complexity | Reliability | Security | Maintenance | Browser Support | Docs Maturity |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **Single-Encode `Bytes` + Bounded `mpsc` (Selected)** | Very High | Minimal | `O(1)` encode + `O(N)` async write | `O(1)` shared payload | `N × 145 kbps` | Universal | Low–Medium | Very High (slow-client isolation) | Per-socket session state | High | Universal (`ws://`) | Very High |
| **Per-Client Encoding** | Poor | Medium | `O(N)` Opus encodes | `O(N)` encoder states | `N × 145 kbps` | Universal | Low | Medium | Same | Medium | Universal | High |
| **Embedded WebRTC SFU** | High | Very Low | High (`N` SRTP encrypts) | High | `N × 145 kbps` | Medium | Very High | Medium | Mandatory DTLS | Low (complex) | Requires HTTPS | Medium |
| **IP Multicast** | Highest | Minimal | `O(1)` | `O(1)` | `1 × 145 kbps` | Poor on Wi-Fi | Medium | Poor (Wi-Fi multicast drops) | Low | Low | **Unsupported in Browsers** | Medium |

---

### 10.6 Mobile Audio Decoding

- **Alternatives Considered:** Self-hosted WASM `libopus` (`opus-decoder` in Web Worker), Native `AudioContext.decodeAudioData()`, WebCodecs `AudioDecoder`, Raw PCM (no decoding).
- **Rejected:** **`decodeAudioData()`** fails inconsistently on iOS Safari for raw/WebM Opus frames and expects full file containers. **`WebCodecs.AudioDecoder`** requires `[SecureContext]` (unavailable on plain HTTP LAN). **Raw PCM** wastes 12× Wi-Fi bandwidth.
- **Selected:** **Self-hosted WASM `libopus` (`opus-decoder` from `wasm-audio-decoders`) executing inside a dedicated Web Worker**, returning `Float32Array` PCM via `Transferable` `postMessage`.
- **Trade-offs Accepted:** ~120 KB one-time WASM asset load from local LAN; minimal mobile CPU overhead (~2–4% single core for stereo 48 kHz Opus decode).

| Option | Performance | Latency | CPU Overhead | Memory Usage | Bandwidth | Cross-Platform | Complexity | Reliability | Security | Maintenance | Browser Support | Docs Maturity |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **WASM `libopus` in Web Worker (Selected)** | High | `< 1 ms`/frame | Low (~2–4% mobile core) | Low (~2–4 MB) | 128 kbps | Identical iOS & Android | Low | **Very High** | Sandbox WASM | High (`wasm-audio-decoders`) | **100% Plain HTTP & HTTPS** | High |
| **Native `decodeAudioData()`** | High (native C++) | Medium (async promise) | Very Low | Low | 128–192 kbps | Poor on iOS for Opus | Medium (muxing Ogg/CAF) | Low on iOS | High | Medium | Broken/quirky on iOS Opus | High |
| **WebCodecs `AudioDecoder`** | Very High | `< 0.5 ms` | Minimal | Minimal | 128 kbps | Modern browsers | Medium | High (on HTTPS) | High | High | **Requires HTTPS** | High |
| **Raw PCM (No Decode)** | Highest | Zero | Minimal | High (JS GC) | **1,536 kbps** | Universal | Low | Medium (Wi-Fi drops) | High | High | Universal | High |

---

### 10.7 Audio Playback Engine

- **Alternatives Considered:** Dual-Backend (`AudioBufferSourceNode` Look-Ahead Scheduler on Plain HTTP + `AudioWorkletNode` Progressive Upgrade on HTTPS), Pure `AudioWorkletNode`, Deprecated `ScriptProcessorNode`, `<audio>` + MSE.
- **Rejected:** **Pure `AudioWorkletNode`** fails completely on plain HTTP (`http://192.168.x.x`). **`ScriptProcessorNode`** runs on the main UI thread (stutters on scroll/DOM updates) and is deprecated. **`<audio>` + MSE** adds multi-second latency and lacks iPhone MSE support.
- **Selected:** **Dual-Backend `AudioRenderer` interface**: Primary Plain-HTTP engine using **Look-Ahead `AudioBufferSourceNode` Scheduling** (`source.start(targetCtxTime)` + `playbackRate` drift control), with automatic progressive upgrade to **`AudioWorkletNode`** when `window.isSecureContext && ctx.audioWorklet` is available.
- **Trade-offs Accepted:** Look-ahead scheduling creates one lightweight `AudioBuffer` + `AudioBufferSourceNode` every 20 ms (50 nodes/s, cheap in modern V8/JavaScriptCore; mitigated by optional 40 ms coalescing if GC pressure appears in profiling).

| Option | Performance | Latency | CPU Overhead | Memory Usage | Bandwidth | Cross-Platform | Complexity | Reliability | Security | Maintenance | Browser Support | Docs Maturity |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **Dual-Backend: Look-Ahead + Worklet Upgrade (Selected)** | High | Low (`150 ms` group buffer) | Low | Low | N/A | iOS & Android | Medium | **Very High** | Works Plain HTTP + HTTPS | High | **100% Plain HTTP & HTTPS** | Very High |
| **Pure `AudioWorkletNode`** | Very High | Very Low | Minimal | Minimal | N/A | Universal (HTTPS) | Medium | Zero on Plain HTTP | Requires HTTPS | High | **Requires HTTPS** | High |
| **`ScriptProcessorNode` (Deprecated)** | Poor (main-thread) | High (4096+ samples) | Medium | Medium | N/A | Legacy | Low | Poor (UI glitching) | Works HTTP | Deprecated | Legacy | Deprecated |
| **`<audio>` + MSE** | Medium | Very High (`1–4 s`) | Low | Medium | N/A | Fails iPhone MSE | High | Poor for live sync | Works HTTP | Low | Partial | High |

---

### 10.8 Audio Synchronization

- **Alternatives Considered:** Snapcast-style (Host sample-derived monotonic timestamps + 4-timestamp SNTP with Min-RTT/Median filter + `AudioContext.getOutputTimestamp()` anchoring + `playbackRate`/Resampling drift control + Per-Device Manual BT Calibration), Naive Arrival Playback, Server-Side Per-Client Delay Queues, External NTP/PTP Daemons.
- **Rejected:** **Naive Arrival Playback** drifts monotonically across devices due to crystal skew (50–100+ ppm = 180–360 ms/hour) and offers no compensation for heterogeneous Bluetooth A2DP delays. **Server-Side Per-Client Delay** cannot measure client audio-clock crystal skew or browser output pipeline latency. **External NTP/PTP** cannot be queried directly from browser JavaScript or run offline without setup.
- **Selected:** **Snapcast-Inspired Distributed Synchronization** (4-timestamp SNTP + N=21 Min-RTT/Median filter + EWMA/linear skew + 3-tier `playbackRate` PI controller + `outputLatency` probe + ±300 ms manual calibration slider).
- **Trade-offs Accepted:** Cannot magically auto-detect unexposed Bluetooth A2DP hardware latency on iOS Safari without user calibration or mic loopback (**POC-2** quantifies exact iOS/Android behavior).

| Option | Performance | Latency | CPU Overhead | Memory Usage | Bandwidth | Cross-Platform | Complexity | Reliability | Security | Maintenance | Browser Support | Docs Maturity |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **SNTP + Median Filter + `playbackRate` + BT Cal (Selected)** | High | Configurable (`150 ms` def.) | Negligible | `< 100 KB` | `< 1 kbps` (pings) | iOS & Android | Medium–High | **High** | Same WS channel | High | **100% Plain HTTP & HTTPS** | High (Snapcast / RFC 5905) |
| **Naive Arrival Playback** | High | Variable | Zero | Zero | Zero | Universal | Minimal | Poor (drifts out of sync) | N/A | Trivial | Universal | N/A |
| **Server-Side Per-Client Delay** | Medium | High | Low | Medium | Same | Universal | Medium | Poor (ignores clock drift) | N/A | Medium | Universal | Low |
| **External NTP/PTP Daemon** | N/A | N/A | N/A | N/A | N/A | Fails offline/browsers | Very High | N/A | N/A | Poor | **Unsupported in Browsers** | High |

---

### 10.9 Device Discovery & Pairing URL

- **Alternatives Considered:** QR Code with Filtered Physical IPv4 (`getifaddrs`) + Optional `mdns-sd` Companion Hostname, mDNS-Only QR URL (`.local`), Manual IP Entry, SSDP/UPnP.
- **Rejected:** **mDNS-Only** fails intermittently on Android Chrome across OEMs (`DNS_PROBE_FINISHED_NXDOMAIN`). **Manual IP Entry** hurts UX. **SSDP/UPnP** cannot be discovered by mobile browsers natively.
- **Selected:** **Offline SVG QR Code encoding Ranked Physical IPv4 (`http://192.168.x.x:PORT/#s=...&t=...`)** discovered via `getifaddrs` (filtering WSL/Docker/VPN/APIPA), plus optional `mdns-sd` companion URL (`mdas.local`) for iOS/Windows convenience.
- **Trade-offs Accepted:** If host DHCP IP changes mid-session, QR must regenerate (handled automatically by NIC watcher).

| Option | Performance | Latency | CPU Overhead | Memory Usage | Bandwidth | Cross-Platform | Complexity | Reliability | Security | Maintenance | Browser Support | Docs Maturity |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **QR Filtered IPv4 + Optional mDNS (Selected)** | Instant | Instant | Negligible | Negligible | Zero | Win/macOS/Linux -> iOS/Android | Low–Medium | **Very High** | Ephemeral token in `#` | High | **100% All Cameras/Browsers** | High |
| **mDNS `.local`-Only QR** | Instant | Fast (when working) | Negligible | Negligible | Low multicast | Fails some Androids | Medium | Medium (Android gaps) | Same | Medium | Poor on Android Chrome | High (RFC 6762) |
| **Manual IP Typing** | Instant | Slow (human error) | Zero | Zero | Zero | Universal | Minimal | Medium (typos) | Weak | High | Universal | N/A |
| **SSDP / UPnP** | N/A | N/A | Low | Low | Multicast | Native only | Medium | Medium | Low | Low | **Unsupported in Browsers** | High |

---

### 10.10 Session Authentication

- **Alternatives Considered:** Ephemeral Session ID + 256-bit Join Token in URL Fragment (`#`) + Optional 4-Digit PIN -> Per-Device Bearer Token, Unauthenticated Open LAN, mTLS Client Certificates, Cloud OAuth/Accounts.
- **Rejected:** **Unauthenticated Open LAN** allows any device on shared Wi-Fi to eavesdrop or flood WebSocket slots. **mTLS** requires complex per-phone cert installation. **Cloud OAuth** violates zero-internet constraint.
- **Selected:** **256-bit CSPRNG Join Token passed in URL Fragment (`#s=...&t=...`)** (never sent in HTTP `Referer` or server HTTP access logs), validated on WebSocket `JOIN` handshake + optional host-configured **4-digit PIN** + per-device reconnect token.
- **Trade-offs Accepted:** Over plain HTTP, a passive Wi-Fi packet sniffer on the same subnet could observe the WebSocket handshake frame (documented transparently in Section 22; mitigated by Optional HTTPS Mode for untrusted LANs).

| Option | Performance | Latency | CPU Overhead | Memory Usage | Bandwidth | Cross-Platform | Complexity | Reliability | Security | Maintenance | Browser Support | Docs Maturity |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **Fragment Token + Optional PIN (Selected)** | Instant | `< 1 ms` check | Negligible | Negligible | `< 100 B` handshake | Universal | Low | Very High | Strong session gating | High | **100% All Browsers** | High |
| **Open / No Auth** | Instant | Zero | Zero | Zero | Zero | Universal | Trivial | High | **Poor** | Trivial | Universal | N/A |
| **mTLS Client Certificates** | Medium | +TLS RTT | Low | Low | TLS | Very hard on iOS/Android | Very High | Low (UX failure) | Very High | Poor | Poor UX | High |
| **External OAuth / Accounts** | Fails offline | High | N/A | N/A | WAN | N/A | High | **Fails Offline** | High | Medium | Universal | High |

---

### 10.11 Local Hosting Architecture

- **Alternatives Considered:** Embedded Axum 0.8 + `rust-embed` inside Tauri v2 Desktop Process, Separate Node.js/Nginx Child Process, External Local Static Server.
- **Rejected:** **Separate Node.js/Nginx** complicates packaging, firewall rules, IPC sync, and lifecycle cleanup (zombie processes on crash).
- **Selected:** **Embedded Axum 0.8 + `rust-embed` inside the single Tauri v2 Rust binary**.
- **Trade-offs Accepted:** Updating frontend assets requires rebuilding the binary (`vite build` -> `cargo build`).

| Option | Performance | Latency | CPU Overhead | Memory Usage | Bandwidth | Cross-Platform | Complexity | Reliability | Security | Maintenance | Browser Support | Docs Maturity |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **Embedded Axum + `rust-embed` (Selected)** | Very High (RAM-served) | `< 1 ms` | Minimal | `< 5 MB` assets | Zero disk I/O | Single binary | Low | **Very High** | Single process boundary | High | Universal | Very High |
| **Separate Node.js/Nginx Process** | Medium–High | Low | Higher | +50–100 MB | Disk I/O | Packaging pain | High (IPC/zombies) | Medium | Larger attack surface | Medium | Universal | High |

---

### 10.12 HTTPS and Certificate Strategy

- **Alternatives Considered:** Plain HTTP Default + Optional Local Root CA (`rcgen` / `mkcert`-style) HTTPS Progressive Upgrade, Mandatory Self-Signed Cert, Mandatory Local Root CA, Public ACME DNS-01 Wildcard.
- **Rejected:** **Mandatory Self-Signed Cert** breaks `wss://` on iOS Safari (`OSStatus -9807`). **Mandatory Local Root CA** ruins 10-second guest onboarding due to multi-step iOS/Android CA trust menus. **ACME DNS-01** requires internet + domain ownership + embeds private keys (security anti-pattern).
- **Selected:** **Plain HTTP (`http://` + `ws://`) as Zero-Friction MVP Default**, paired with an **Optional Local Root CA (`rcgen` + `rustls`) HTTPS Mode** in Post-MVP settings for fixed home setups, sharing one `isSecureContext`-aware frontend.
- **Trade-offs Accepted:** Default HTTP mode forfeits `[SecureContext]`-only APIs (`AudioWorklet`, `navigator.audioSession`, `WakeLock`, PWA install) in favor of universal 10-second guest access.

| Option | Performance | Latency | CPU Overhead | Memory Usage | Bandwidth | Cross-Platform | Complexity | Reliability | Security | Maintenance | Browser Support | Docs Maturity |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **Plain HTTP Default + Optional CA HTTPS (Selected)** | High | Lowest | Zero TLS (MVP) | Minimal | Zero TLS overhead | Universal | Low (MVP) / Med (HTTPS opt) | **Very High (0 cert blocks)** | Token auth (MVP); Full TLS (Opt) | High | **100% Zero-Friction** | High |
| **Mandatory Self-Signed TLS** | High | Low | Low (`rustls`) | Low | +TLS framing | **Broken on iOS Safari `wss://`** | Low | **Broken on iOS** | Vulnerable to blind click-through | Low | Fails iOS `wss://` (`-9807`) | High |
| **Mandatory Custom Root CA** | High | Low | Low | Low | +TLS framing | Painful OS install | High | Low (guest drop-off) | Very High | Medium | Works only after manual CA trust | High |
| **ACME DNS-01 Wildcard** | High | Low | Low | Low | +TLS framing | Requires internet/domain | High | Fails offline setup | Risky (bundled privkey) | Poor | Works if DNS works | Medium |

---

### 10.13 Frontend Framework (Mobile Receiver & Host UI)

- **Alternatives Considered:** Vite + Preact + TypeScript, Vite + React + TypeScript, Next.js, Vanilla TypeScript.
- **Rejected:** **Next.js** is designed for SSR/RSC/Node servers and adds ~80–150 KB+ runtime bloat and routing machinery completely unnecessary for a single-page real-time audio receiver embedded in Rust. **React** (~45 KB gzipped) adds 10× more runtime weight than Preact for a single-screen audio player. **Pure Vanilla TS** creates tedious DOM state reconciliation for reactive diagnostics tables and modals.
- **Selected:** **Vite + Preact + TypeScript** (~4 KB gzipped UI runtime; < 25 KB total JS+CSS UI excluding WASM), with all audio/WS/sync/worker logic isolated in pure framework-agnostic TypeScript modules.
- **Trade-offs Accepted:** Smaller ecosystem than React (irrelevant here since the receiver uses custom minimal UI controls with zero third-party UI kits).

| Option | Performance | Latency | CPU Overhead | Memory Usage | Bandwidth (Initial Load) | Cross-Platform | Complexity | Reliability | Security | Maintenance | Browser Support | Docs Maturity |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **Vite + Preact + TS (Selected)** | Very High | Instant load | Minimal | Minimal | **~20–25 KB** (+120 KB WASM) | Universal | Low | Very High | Minimal dependency tree | High | ES2020+ (iOS 14+/Chrome 90+) | High |
| **Vite + React + TS** | High | Fast | Low | Low–Med | ~55–70 KB (+WASM) | Universal | Low | Very High | Low | Very High | ES2020+ | Very High |
| **Next.js** | Medium (hydration) | Slower load | Medium | Higher | ~120–200+ KB (+WASM) | Universal | High (static export quirks) | Medium | Larger dep tree | Medium | ES2020+ | Very High |
| **Vanilla TypeScript** | Highest | Instant | Minimal | Minimal | ~10–15 KB (+WASM) | Universal | Medium (DOM boilerplate) | High | Minimal | Medium | ES2020+ | High |

---

### 10.14 Background Playback Strategy

- **Alternatives Considered:** Looping Silent `<audio>` Anchor + `MediaSession` + `visibilitychange` Reconnect (+ HTTPS `navigator.audioSession` & `WakeLock` upgrade), Pure `AudioContext` only, Native Mobile Companion Apps.
- **Rejected:** **Pure `AudioContext` only** is muted by the iOS hardware silent switch and suspended on iOS lock screen. **Native Mobile Apps** violate Constraint 4.2 (*No Native Mobile Application* for MVP).
- **Selected:** **Silent `<audio>` Element Anchor + `MediaSession` Metadata/Handlers + `visibilitychange` Fast-Resync** (plus progressive `navigator.audioSession.type = 'playback'` and `navigator.wakeLock` when running under Optional HTTPS Mode).
- **Trade-offs Accepted:** Plain-HTTP iOS Safari can still suspend JavaScript/WebSockets on prolonged screen lock (verified in **POC-3**); users are advised to keep the screen active/dimmed during long movies in plain HTTP mode, or enable Optional HTTPS Mode / future native wrapper.

| Option | Performance | Latency | CPU Overhead | Memory Usage | Bandwidth | Cross-Platform | Complexity | Reliability | Security | Maintenance | Browser Support | Docs Maturity |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **Silent `<audio>` + `MediaSession` + HTTPS Upgrade (Selected)** | High | Unchanged | Negligible | Negligible | `< 2 KB` silent loop | Best achievable in browser | Low–Medium | Medium–High (Android high; iOS tab best-effort) | Plain HTTP + HTTPS | High | All modern mobile browsers | Medium–High (**POC-3**) |
| **Pure `AudioContext`** | High | Unchanged | Zero | Zero | Zero | Fails iOS silent switch/lock | Minimal | Poor on iOS | Same | High | Fails background iOS | High |
| **Native iOS/Android App** | Highest | Lowest | Minimal | Minimal | Zero extra | Requires App Store / sideload | Very High (2 codebases) | **Highest (OS background audio)** | Full native | High cost | **Violates MVP Constraint 4.2** | Very High |

---

## 11. Final Technology Selection

| Layer | Selected Technology | Crate / Package | Rationale Summary |
| :--- | :--- | :--- | :--- |
| **Desktop Shell** | Tauri v2 | `tauri = "2"` | Lightweight Rust core + OS WebView2 UI + tray; ~10× smaller footprint than Electron. |
| **Async Runtime** | Tokio (Multi-threaded) | `tokio = "1"` | Standard production async runtime powering Axum, timers, and channel fan-out. |
| **HTTP / WS Server** | Axum 0.8 + Tower-HTTP + `rust-embed` | `axum = "0.8"`, `tower-http`, `rust-embed` | Zero-copy static asset embedding; first-class WebSocket upgrade; `TCP_NODELAY` support. |
| **Audio Capture (Win)** | WASAPI Shared Loopback | `wasapi` (behind `AudioCaptureSource` trait) | Direct access to `AUDCLNT_STREAMFLAGS_LOOPBACK`, silence events, and `DEVICE_INVALIDATED` recovery; future traits for `cpal` CoreAudio Tap & PipeWire. |
| **Lock-Free Audio Bridge** | SPSC Ring Buffer | `rtrb` | Real-time safe (`no_alloc`, `no_lock`) handoff from OS audio callback thread to encoder thread. |
| **Host Resampler** | Sinc/FFT Resampler | `rubato` | Converts arbitrary 44.1/48/96 kHz multi-channel OS mix formats cleanly to 48 kHz stereo `f32`. |
| **Host Audio Encoder** | `libopus` 1.5.x | `opus-codec` (fallback: `rusty-opus`) | Single-pass 20 ms 48 kHz stereo encoding at 128 kbps; AVX2/SSE2 optimized; low delay. |
| **LAN IP & mDNS** | Explicit NIC Enumeration + Optional mDNS | `getifaddrs`, `mdns-sd` | Reliably filters WSL/Docker/VPN adapters offline; `mdns-sd` bound to selected physical NIC. |
| **QR Generation** | Local SVG QR Encoder | `qrcode` | Instant offline SVG rendering with zero external APIs. |
| **Receiver UI** | Vite + Preact + TypeScript | `preact`, `vite` | ~4 KB UI runtime; builds to tiny static bundle embedded directly into Rust binary. |
| **Receiver Decoder** | WASM `libopus` in Web Worker | `opus-decoder` (`wasm-audio-decoders`) | Deterministic decoding across iOS Safari and Android Chrome over plain HTTP. |
| **Receiver Playback** | `AudioContext` Look-Ahead Scheduler (+ `AudioWorklet` on HTTPS) | Web Audio API | Universal plain HTTP compatibility with `playbackRate` drift control and progressive upgrade. |

---

## 12. High-Level System Architecture

### 12.1 End-to-End Architecture Diagram

```mermaid
flowchart TB
    subgraph DESKTOP["Desktop Host Process (Tauri v2 + Rust)"]
        direction TB
        OS_AUD["OS System Audio Mix (Windows WASAPI / macOS CoreAudio Tap / Linux PipeWire)"]
        CAP["Audio Capture Thread (Real-Time Loopback + Silence Synthesizer)"]
        RTRB["Lock-Free SPSC Ring Buffer (rtrb)"]
        ENC["Resampler (rubato -> 48kHz Stereo) + Single-Pass Opus Encoder (libopus)"]
        PKT["Audio Packetizer (20B Header + Opus Frame -> Arc Bytes)"]
        DIST["Broadcast Fan-Out (Per-Client Bounded mpsc, Drop-Oldest)"]
        HTTP["Embedded Axum 0.8 HTTP + WS Server (rust-embed Assets, TCP_NODELAY)"]
        SESS["Session Manager + Auth + Device Registry + TimeSync Responder"]
        NET["LAN NIC Discovery (getifaddrs) + Optional mDNS (mdns-sd) + QR SVG"]
        HOSTUI["Tauri WebView Host Dashboard (Controls, QR Code, Health Metrics)"]

        OS_AUD --> CAP
        CAP --> RTRB
        RTRB --> ENC
        ENC --> PKT
        PKT --> DIST
        DIST --> HTTP
        SESS --> HTTP
        NET --> SESS
        SESS --> HOSTUI
        NET --> HOSTUI
    end

    subgraph LAN["Offline Local Area Network (Wi-Fi / Ethernet, Zero Internet)"]
        WS1["ws://192.168.x.x:8765/ws (Client 1)"]
        WS2["ws://192.168.x.x:8765/ws (Client 2)"]
        WSN["ws://192.168.x.x:8765/ws (Client N)"]
    end

    HTTP <--> WS1
    HTTP <--> WS2
    HTTP <--> WSN

    subgraph PHONE["Mobile Receiver Browser (iOS Safari / Android Chrome - Plain HTTP)"]
        direction TB
        WSC["WebSocket Client (Binary Audio + JSON Control/Sync)"]
        TIME["SNTP Clock Sync (4-Timestamp + N=21 Min-RTT/Median Filter)"]
        DEC["Web Worker: WASM opus-decoder (Float32Array PCM Transferable)"]
        JBUF["Jitter & Playout Buffer (Target = host_ts + 150ms - outLat - manualCal)"]
        DRIFT["3-Tier Drift Controller (Deadband / PI playbackRate / Hard Resync)"]
        PLAY["AudioContext Look-Ahead AudioBufferSourceNode + GainNode"]
        ANCHOR["Background Anchor (Silent audio element + MediaSession API)"]
        BT["Phone OS Audio Router -> Bluetooth A2DP Earphones / Speakers"]

        WSC --> TIME
        WSC --> DEC
        DEC --> JBUF
        TIME --> DRIFT
        JBUF --> DRIFT
        DRIFT --> PLAY
        PLAY --> ANCHOR
        PLAY --> BT
    end

    WS1 <--> WSC
```

### 12.2 End-to-End Latency Budget (Default Balanced Movie Profile)

| Pipeline Stage | Typical Budget | Notes |
| :--- | :--- | :--- |
| **1. OS WASAPI Loopback Capture Period** | `10 ms` | Event-driven shared-mode engine period |
| **2. Resample + Opus Frame Accumulation & Lookahead** | `26.5 ms` | 20 ms frame size + 6.5 ms CELT/SILK algorithmic lookahead |
| **3. Host Packetization + Kernel TCP Send (`TCP_NODELAY`)** | `1–2 ms` | Single-encode `Bytes` clone + non-blocking socket write |
| **4. Wi-Fi LAN Transit (5 GHz Healthy / 2.4 GHz Loaded)** | `2–12 ms` | Includes 802.11 MAC contention and occasional L2 retry |
| **5. Receiver WASM Decode (Web Worker) + Transfer** | `1–3 ms` | `opus-decoder` decode + `Transferable` `postMessage` |
| **6. Receiver Target Group Buffer (`D_group`)** | `150 ms` | Absorbs Wi-Fi jitter + allows aligning faster devices to slowest |
| **7. Phone OS Audio Mixer + Wired vs. BT A2DP Output** | `15–30 ms` (wired) / `120–280 ms` (BT A2DP) | Compensated per-device via `outputLatency` + Manual Calibration |
| **Total Host-to-Ear (Wired)** | **`~200–215 ms`** | Configurable down to **`~105–130 ms`** in Low-Latency Mode (10 ms frames, 80 ms buffer) |
| **Total Host-to-Ear (Bluetooth A2DP)** | **`~310–480 ms`** | Hardware A2DP floor; **all listeners remain within ±15–35 ms of each other** |

---

## 13. Detailed Component Architecture

### 13.1 Desktop Threading & Async Concurrency Model

Real-time audio callbacks **must never** acquire async mutexes, allocate heap memory, or await I/O. The desktop backend enforces strict thread isolation:

```mermaid
flowchart LR
    T1["Thread 1: OS Real-Time Audio Capture (MMCSS Pro Audio Priority)"] -->|"rtrb Lock-Free Push (f32 interleaved)"| T2["Thread 2: Dedicated Audio Processing & Opus Encoder Thread"]
    T2 -->|"tokio::sync::mpsc::try_send(Bytes)"| T3["Tokio Multi-Thread Runtime: Distributor Task"]
    T3 -->|"Bounded mpsc::try_send (cap=12, Drop-Oldest)"| T4A["Client Writer Task 1 (TCP_NODELAY)"]
    T3 -->|"Bounded mpsc::try_send (cap=12, Drop-Oldest)"| T4B["Client Writer Task N (TCP_NODELAY)"]
    T5["Tauri Main GUI Thread (WebView2 + Tray)"] <-->|"Tauri Commands / Events + Shared RwLock Snapshot"| T3
```

1. **Thread 1 — OS Capture Thread:** Elevated via Windows MMCSS (`AvSetMmThreadCharacteristicsW("Pro Audio")`). Reads WASAPI buffers, handles silence timeouts, converts sample format (`i16`/`i24`/`f32`) to normalized `f32`, attaches monotonic frame sequence & host timestamp (`Instant`), and pushes into `rtrb::Producer<AudioBlock>`. Never blocks.
2. **Thread 2 — Dedicated Encoder Thread:** Blocking pop/poll on `rtrb::Consumer<AudioBlock>` with a 20 ms watchdog timer (synthesizes silence frames if OS WASAPI stalls during silence). Resamples via `rubato` if capture rate != 48,000 Hz, downmixes/upmixes channels to 2.0 Stereo, encodes 960 samples/ch via `libopus`, prepends the 20-byte binary header, wraps into immutable `bytes::Bytes`, and sends via `try_send` into the Tokio distributor.
3. **Tokio Async Runtime:** Handles Axum HTTP static asset delivery, WebSocket upgrades, SNTP `TIME_SYNC_REQ` fast-path replies (stamped immediately on socket read before async scheduling overhead), and per-client writer tasks.
4. **Tauri Main Thread:** Renders the host UI and receives throttled status snapshots (e.g., 4 Hz UI telemetry updates) without interfering with audio packet paths.

### 13.2 Mobile Receiver Concurrency Architecture

1. **Main Thread (UI + `AudioContext` Scheduler):** Runs lightweight Preact state + `WebSocket` receiver + `TimeSyncEngine` + `LookAheadScheduler` (25 ms `setInterval` / `MessageChannel` tick scheduling buffers 80–150 ms ahead on `AudioContext.currentTime`).
2. **Audio Decode Web Worker:** Hosts `opus-decoder.wasm` (`WebAssembly`). Receives raw Opus binary slice (`ArrayBuffer`, transferred), decodes to `Float32Array` left/right channels, and transfers decoded buffers back to main thread with zero memory copy (`postMessage([pcmL.buffer, pcmR.buffer], [pcmL.buffer, pcmR.buffer])`).
3. **(HTTPS Mode Only) `AudioWorkletGlobalScope`:** When `window.isSecureContext === true`, PCM frames feed a custom `AudioWorkletProcessor` with fractional cubic/Hermite sample-rate adjustment instead of `AudioBufferSourceNode` scheduling.

---

## 14. Desktop Application Architecture

### 14.1 Application Shell & Lifecycle (Tauri v2)

- **Bootstrap Sequence:**
  1. Initialize structured logging (`tracing` + rolling local log file in `%LOCALAPPDATA%\mdas\logs`).
  2. Probe physical LAN interfaces via `getifaddrs` and bind Axum `TcpListener` to `0.0.0.0:8765` (falling back to `8766..8780` or ephemeral `:0` if port occupied).
  3. Set `TCP_NODELAY` on accepted sockets via custom listener wrapper / `socket2`.
  4. Generate initial active `Session` (UUIDv4 `session_id`, 32-byte CSPRNG `join_token`, optional 4-digit PIN), render SVG QR code, and launch Tauri window.
  5. Do **not** auto-open audio capture until the user clicks **Start Streaming** (or enable auto-start toggle in settings) to avoid idle CPU/MMCSS usage.
- **System Tray & Close Behavior:** Closing the window optionally minimizes to system tray while keeping the Axum server and audio capture live; tray menu offers *Show Window*, *Pause/Resume*, *Copy Join URL*, and *Quit*.
- **Windows Firewall Integration:** On first launch, binding `0.0.0.0` triggers Windows Defender Firewall's standard prompt. The host UI displays a 1-time check banner (*"If phones cannot connect, verify Windows Firewall allows MDAS on Private networks"*), and the NSIS/MSI installer (Post-MVP) registers an explicit inbound TCP rule for the signed executable.

### 14.2 Desktop Host Dashboard UI

- **Primary Panel:** Active LAN IP selector dropdown (showing adapter name + IPv4), QR code SVG with Copy URL button, Session PIN toggle, Stream status badge (`Stopped` / `Streaming` / `Paused`), Audio input source selector (Default Render Device or explicit WASAPI output device), and live stereo VU meter.
- **Receiver Table:** Lists each connected phone (`device_id`, `nickname`, `browser/OS`, `RTT ms`, `jitter ms`, `buffer health %`, `manual cal ms`, `status`), with one-click **Remove** button.
- **Diagnostics Drawer:** Shows active Opus bitrate, dropped frame counters per client, packet rate (`50 pkt/s`), and network change warnings.

---

## 15. Mobile Receiver Architecture

### 15.1 Zero-CDN Bundling & Plain-HTTP Compliance

- Built with `vite build` into `dist/` containing `index.html`, `app.[hash].js`, `decode.worker.[hash].js`, `opus-decoder.wasm`, `silent-loop.mp3` (1-second valid silent MP3, < 2 KB), and inline SVG icons.
- Zero external Google Fonts, zero analytics SDKs, zero CDN imports.
- `vite.config.ts` bundles the Web Worker (`worker: { format: 'es' }`) and copies the self-hosted `.wasm` asset with immutable `Cache-Control` headers.

### 15.2 Receiver UI State Machine

1. **`PARSING_FRAGMENT`:** Extracts `s` (sessionId) and `t` (joinToken) from `window.location.hash` immediately on load, then calls `history.replaceState(null, '', '/')` so the secret token does not linger in browser history screenshots.
2. **`PRE_JOIN`:** Displays session title, optional Nickname input (persisted in `localStorage`), optional 4-digit PIN input (if `GET /api/session/public` reports `pinRequired: true`), and a prominent **"Tap to Join & Listen"** button. *(Crucial: This button tap is the mandatory user gesture that creates/resumes `AudioContext` and starts the silent `<audio>` anchor!)*
3. **`SYNCING`:** WebSocket connected and authenticated; runs 10-packet fast SNTP clock-sync burst (`~300 ms`) while filling the initial 150 ms jitter buffer.
4. **`PLAYING`:** Audio streaming live. Displays minimal dark-room-friendly UI: Big Mute/Play toggle, Volume slider, **Sync Calibration Slider (`-300 ms` to `+300 ms`, `5 ms` steps)** with quick presets (`Wired 0 ms`, `AirPods / AAC ~180 ms`, `Android BT ~220 ms`), Connection Quality pill (`Good` / `Jittery` / `Reconnecting`), and Collapsible Diagnostics (`RTT`, `Clock Offset`, `Buffer ms`, `Sync Error ms`, `SecureContext Mode`).
5. **`RECOVERING`:** Network or iOS tab suspension detected; shows non-blocking banner *"Reconnecting to host..."* with automatic backoff.
6. **`DISCONNECTED / KICKED / EXPIRED`:** Clear actionable message (e.g., *"Removed by host"*, *"Session ended"*, or *"Wi-Fi changed — please rescan QR code"*).

---

## 16. Audio Capture and Processing Pipeline

### 16.1 Complete Pipeline Diagram

```mermaid
flowchart LR
    A["Desktop Render Mix (44.1/48/96 kHz, 2-7.1 ch)"] --> B["OS Capture Adapter (WASAPI Loopback / CoreAudio Tap / PipeWire)"]
    B --> C["Format Unifier (to f32 interleaved + Silence Watchdog)"]
    C --> D["rtrb Lock-Free Ring Buffer"]
    D --> E["Channel Downmix (to 2.0 Stereo) + rubato Resampler (to 48,000 Hz)"]
    E --> F["Opus Encoder (libopus 1.5.x, 960 samples/ch = 20ms, 128 kbps CVBR)"]
    F --> G["Packetizer (20B Header + Seq + Monotonic host_ts_us -> Bytes)"]
    G --> H["WebSocket Fan-Out (TCP_NODELAY)"]
    H --> I["Mobile Worker (WASM opus-decoder -> Float32Array L/R)"]
    I --> J["Jitter Buffer + SNTP Sync + 3-Tier Drift Control"]
    J --> K["AudioBufferSourceNode / AudioWorklet -> GainNode -> OS BT A2DP"]
```

### 16.2 Windows WASAPI Loopback Edge-Case Handling

Based on Microsoft WASAPI documentation, two mandatory behaviors must be built into `audio-capture-win`:

```mermaid
stateDiagram-v2
    [*] --> Initializing
    Initializing --> Streaming: IAudioClient Initialize (SHARED + LOOPBACK)
    Initializing --> ReinitBackoff: Device not found or error
    Streaming --> Streaming: GetBuffer frames > 0 -> push rtrb
    Streaming --> SilenceSynthesizer: WaitForSingleObject timeout (20ms, 0 frames)
    SilenceSynthesizer --> Streaming: Push 20ms zero-PCM block, keep sample clock continuous
    Streaming --> DeviceInvalidated: AUDCLNT_E_DEVICE_INVALIDATED (0x88890004)
    DeviceInvalidated --> ReinitBackoff: Drop AudioClient/CaptureClient, wait 250ms
    ReinitBackoff --> Initializing: Re-query default render endpoint & mix format
```

1. **WASAPI Silence Stall:** WASAPI loopback only fires capture events when audio is actively mixed to the render endpoint. When the user pauses a movie or desktop audio is silent, `GetNextPacketSize()` returns `0`. If unhandled, the stream freezes, host timestamps stop advancing, and receivers underflow/buzz on resume. **Solution:** The capture loop waits with a **15 ms event timeout**; if elapsed without frames, it advances the sample counter and injects exact elapsed silent `f32` frames (`0.0`) so Opus encodes minimal DTX/silence frames (~3–8 bytes/packet) and the global playback clock remains unbroken.
2. **`AUDCLNT_E_DEVICE_INVALIDATED` (`0x88890004`):** Occurs whenever the Windows user plugs/unplugs headphones, switches default speakers, changes Windows sample rate in Sound Settings, or wakes from sleep. **Solution:** Catch `AUDCLNT_E_DEVICE_INVALIDATED`, release all COM interfaces, re-enumerate `eRender` / `eConsole` default endpoint, re-initialize `rubato` if the new device's mix rate changed (e.g., 44.1 kHz -> 48 kHz), and continue seamlessly with a continuous monotonic `host_ts_us` timeline.

### 16.3 Opus Codec Profiles (RFC 6716)

| Profile Name | Frame Size | Algorithmic Delay | Application Mode | Bitrate (Stereo) | FEC / DTX | Target Use Case |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **Balanced Movie (Default)** | `20 ms` (960 smp) | `26.5 ms` | `AUDIO` | `128 kbps` CVBR | In-band FEC Off (TCP reliable), DTX On | Movies, TV, YouTube, general music |
| **Low-Latency Wired** | `10 ms` (480 smp) | `12.5 ms` | `RESTRICTED_LOWDELAY` | `160 kbps` CVBR | FEC Off, DTX On | Gaming / desktop monitor lip-sync |
| **High-Fidelity Music** | `20 ms` (960 smp) | `26.5 ms` | `AUDIO` | `192 kbps` CVBR | FEC Off, DTX Off | Critical music listening (<= 10 receivers) |
| **Congested Wi-Fi / Large Group** | `20 ms` (960 smp) | `26.5 ms` | `AUDIO` | `64 kbps` CVBR | FEC Off, DTX On | 2.4 GHz Wi-Fi or 20–50 listeners |

---

## 17. Network and Transport Architecture

### 17.1 Physical LAN Interface Discovery & Filtering

Instead of `UdpSocket::connect("8.8.8.8:80")`, the `net-discovery` module enumerates OS adapters via `getifaddrs`:
1. Keep only interfaces where `IFF_UP` is set, `!IFF_LOOPBACK`, and address is `IpAddr::V4` (with optional IPv6 link-local/ULA tracking for future dual-stack).
2. Reject **APIPA** (`169.254.0.0/16`) and non-RFC1918 unless explicitly selected.
3. Blacklist virtual/bridge/tunnel interface names (case-insensitive substring match):
   - Windows: `vethernet`, `hyper-v`, `wsl`, `vmware`, `virtualbox`, `vbox`, `zerotier`, `tailscale`, `wireguard`, `wintun`, `tap`, `nordlynx`, `loopback`
   - Linux/macOS: `docker`, `br-`, `veth`, `tun`, `tap`, `wg`, `utun`, `awdl`, `llw`, `vmnet`
4. Score remaining physical adapters: Wired Ethernet (`+100`) > Wi-Fi (`+80`) > Other RFC 1918 (`+50`). Expose the full ranked list in the desktop dropdown so multi-homed hosts (e.g., Ethernet + local Wi-Fi Hotspot) can choose explicitly.

### 17.2 Backpressure, `TCP_NODELAY`, and Slow-Consumer Isolation

- Every accepted TCP socket sets `stream.set_nodelay(true)` to disable Nagle's algorithm. Without `TCP_NODELAY`, 20 ms Opus packets (~320 bytes) would be held up to 40–200 ms waiting for ACKs or MSS coalescing, ruining synchronization.
- Each connected WebSocket writer task owns a bounded `tokio::sync::mpsc::channel<Bytes>(12)` (holding at most `240 ms` of audio) or reads from a ring queue with **drop-oldest** semantics:
  - When a phone experiences temporary Wi-Fi interference and its TCP send buffer fills, its `mpsc` queue reaches 12 frames.
  - The distributor **never awaits** a slow client's channel—it pops the oldest un-sent audio packet for that specific client, pushes the newest frame, and increments `client.dropped_tx_frames`.
  - If a client stalls for `> 10 seconds` (missed heartbeats or TCP write timeout), the writer task closes cleanly without affecting any other receiver.

### 17.3 Same-Origin Routing & Chrome LNA / iOS Local Network Compliance

- Receiver HTML/JS/WASM and WebSocket `/ws` share the exact same `<scheme>://<LAN-IP>:<PORT>` origin.
- Under Chrome 142–147 Local Network Access (LNA) rules, `local -> local` same-origin connections do **not** cross the `Public -> Local` lattice boundary and trigger zero LNA prompts or blocks.
- Under iOS 14+ Local Network Privacy, iOS Safari loads `http://192.168.x.x` directly; if a guest uses Chrome/Edge on iOS, the receiver displays a helpful prompt hint (*"If iOS asks to allow Local Network access, tap Allow"*).

---

## 18. Audio Synchronization Architecture

### 18.1 Clock Model & Timeline Equation

Each device has an independent crystal oscillator with ±20–100 ppm drift. We establish a shared virtual timeline anchored to the **Host Monotonic Sample Clock**:

1. **Host Capture Timestamp (`host_ts_us: u64`):**
   - Anchor `host_epoch = std::time::Instant::now()` when the streaming session begins.
   - Advance `host_ts_us` primarily by exact cumulative 48 kHz encoded sample count (`total_samples * 1_000_000 / 48_000`), periodically sanity-bounded against `Instant::elapsed()` so capture rate and wall monotonic clock stay aligned without jitter from OS thread wakeups.

2. **4-Timestamp SNTP Clock Synchronization (`t1, t2, t3, t4`):**
   - Every `2,000 ms` (and in a rapid **10-packet burst at 50 ms intervals** upon join or foreground resume), the receiver sends `TIME_SYNC_REQ { client_seq, t1_us }` where `t1_us = performance.now() * 1000`.
   - Host records `t2_us` immediately on WebSocket frame receipt, and stamps `t3_us` right before writing `TIME_SYNC_RESP { client_seq, t1_us, t2_us, t3_us }`.
   - Receiver records `t4_us = performance.now() * 1000` on receipt.
   - Standard offset & RTT calculation:
     $$\text{RTT} = (t_4 - t_1) - (t_3 - t_2)$$
     $$\theta = \frac{(t_2 - t_1) + (t_3 - t_4)}{2}$$
     where `host_time_us ≈ client_perf_us + θ`.

3. **Outlier Rejection (Snapcast-Style Sliding Window Filter):**
   - Store the last `N = 21` `(RTT, θ)` samples in a circular buffer.
   - Wi-Fi queuing spikes produce asymmetric RTTs (e.g., downlink burst delays `t4`). To prevent asymmetric jitter from biasing `θ`, sort the 21 samples by `RTT`, keep the **lowest-RTT 25% quartile** (lowest 5 samples), and take their **median `θ_filtered`**.
   - Smooth `θ_filtered` into `clock_offset_us` using a bounded slew EWMA (`α = 0.15` once converged; fast-snap on join burst) and track long-term skew `skew_ppm` via linear regression over the last 60 seconds.

4. **Anchoring `performance.now()` to `AudioContext.currentTime`:**
   - JavaScript `performance.now()` and `AudioContext.currentTime` tick on **different clocks** (OS monotonic vs. audio DAC crystal).
   - At every scheduling tick, query `const ts = audioCtx.getOutputTimestamp()` (falling back to `(audioCtx.currentTime, performance.now())` if `ts.contextTime === 0` prior to first hardware quantum):
     $$\text{audio\_epoch\_perf\_ms} = ts.\text{performanceTime} - (ts.\text{contextTime} \times 1000)$$
   - Any host timestamp `host_ts_us` maps cleanly to the exact `AudioContext` timeline:
     $$\text{frame\_ctx\_s}(host\_ts\_us) = \frac{(host\_ts\_us - \text{clock\_offset\_us}) / 1000 - \text{audio\_epoch\_perf\_ms}}{1000}$$

5. **Target Playout Time & Latency Compensation:**
   - Given group buffer delay `D_group` (default `0.150 s`), browser-reported output latency `L_out` (`audioCtx.outputLatency || audioCtx.baseLatency || 0`), and user manual calibration `L_cal` (`[-0.300, +0.300] s`):
     $$\text{target\_play\_ctx\_s} = \text{frame\_ctx\_s}(host\_ts\_us) + D_{\text{group}} - L_{\text{out}} - L_{\text{cal}}$$
   - Notice the sign: a device with **higher** Bluetooth latency (`L_out` or `L_cal` larger) schedules its `AudioBufferSourceNode` **earlier** in `AudioContext` time (`target_play_ctx_s` smaller) so sound exits the earbuds simultaneously with a wired phone!
   - Constraint: `D_group` must satisfy `D_group > max_wifi_jitter + (L_out + L_cal)` for the slowest calibrated BT device (`L_cal > 0` up to `0.300 s` implies `D_group` auto-expands or defaults to `0.250–0.350 s` if any participant enables >150 ms positive compensation, OR calibration is expressed relative to a shared group baseline `D_group = 0.250 s` with `L_cal ∈ [-0.200, +0.200] s` so wired listeners wait +200 ms to match Bluetooth!).
   - **Critical Group Sync Insight:** To keep a wired phone and a 200 ms Bluetooth phone in sync, the **wired phone** must delay slightly more (`+200 ms`) or the **BT phone** must play earlier inside a sufficiently large `D_group` (`>= 250 ms`). **Ratified Design:** Use `D_group = 250 ms` when Bluetooth compensation is active (`150 ms` when all listeners are low-latency/wired), and normalize calibration around `0 ms` offset with range `-200 ms` (play earlier, for high-latency BT earbuds) to `+200 ms` (play later, for ultra-low-latency wired speakers if needed).

### 18.2 3-Tier Drift Controller Pseudocode

```typescript
// Executed for each decoded 20ms frame (960 samples @ 48kHz) in LookAheadScheduler
const DEADBAND_S = 0.002;      // ±2 ms: zero pitch change
const HARD_RESYNC_S = 0.040;   // ±40 ms: crossfade jump
const MAX_RATE_DELTA = 0.005;  // ±0.5% playbackRate (~8.6 cents, virtually imperceptible)

function scheduleFrame(pcmL: Float32Array, pcmR: Float32Array, hostTsUs: number): void {
  const idealCtxTime = hostTsToCtxTime(hostTsUs) + groupDelaySec - effectiveLatencyCompensationSec();
  const now = audioCtx.currentTime;

  // Drop stale frames that are already too far in the past to play
  if (idealCtxTime + FRAME_DURATION_S < now + 0.005) {
    metrics.droppedLateFrames++;
    return;
  }

  if (!schedulerInitialized) {
    nextPlayTimeCtx = Math.max(idealCtxTime, now + 0.040);
    schedulerInitialized = true;
  }

  const syncErrorSec = nextPlayTimeCtx - idealCtxTime; // (+) playing late, (-) playing early

  let playbackRate = 1.0;
  if (Math.abs(syncErrorSec) >= HARD_RESYNC_S) {
    // Tier 3: Hard Resync (e.g., after network spike or wake)
    // Apply 5ms linear fade-out/fade-in envelope on splice to prevent audible click
    applyMicroCrossfade(pcmL, pcmR, 240); // 240 samples = 5ms @ 48kHz
    nextPlayTimeCtx = Math.max(idealCtxTime, now + 0.020);
    integralError = 0;
    metrics.hardResyncCount++;
  } else if (Math.abs(syncErrorSec) > DEADBAND_S) {
    // Tier 2: PI Soft-Lock via AudioBufferSourceNode.playbackRate
    integralError = clamp(integralError + syncErrorSec * FRAME_DURATION_S, -0.05, 0.05);
    const correction = KP * syncErrorSec + KI * integralError;
    // If playing late (syncErrorSec > 0), speed up (> 1.0) to advance nextPlayTimeCtx closer to ideal
    playbackRate = clamp(1.0 + correction, 1.0 - MAX_RATE_DELTA, 1.0 + MAX_RATE_DELTA);
  } else {
    // Tier 1: Deadband Lock
    playbackRate = 1.0;
    integralError *= 0.95;
  }

  const buf = audioCtx.createBuffer(2, pcmL.length, 48000);
  buf.copyToChannel(pcmL, 0);
  buf.copyToChannel(pcmR, 1);

  const src = audioCtx.createBufferSource();
  src.buffer = buf;
  src.playbackRate.value = playbackRate;
  src.connect(masterGainNode);
  src.start(nextPlayTimeCtx);

  // Advance cursor by actual scaled duration to remain sample-gapless
  nextPlayTimeCtx += (pcmL.length / 48000) / playbackRate;
}
```

### 18.3 Realistic Synchronization Targets & Bluetooth Calibration

- **Wired / Built-in Speakers (Android Chrome & iOS Safari):** **±5–15 ms** inter-device synchronization error without manual tuning (Android reports `outputLatency`; iOS internal speaker latency is small ~10–25 ms).
- **Heterogeneous Bluetooth A2DP Earphones (SBC/AAC/aptX/LDAC):** Raw uncalibrated BT delays span **120–300+ ms**, and iOS Safari frequently reports `outputLatency === 0` for Web Audio over Bluetooth. Therefore:
  1. Never claim zero-calibration magic sync across arbitrary Bluetooth earphones.
  2. Read `audioCtx.outputLatency` as the initial seed when `> 0.020 s` (primarily effective on Android Chrome).
  3. Expose a **Sync Offset Slider (`-250 ms` to `+250 ms`)** directly on the main receiver player screen alongside preset buttons and an optional Post-MVP **1 Hz Host Clap-Pulse Helper**—achieving **±15–35 ms** calibrated group sync across mixed iPhones and Androids.

---

## 19. Session and Device Management

### 19.1 Session Lifecycle State Machine

```mermaid
stateDiagram-v2
    [*] --> Created: Host app launches & binds NIC
    Created --> Streaming: User clicks Start Streaming
    Streaming --> Paused: User clicks Pause (silent keepalive sent)
    Paused --> Streaming: User clicks Resume
    Streaming --> Stopped: User clicks Stop (clients notified)
    Paused --> Stopped: User clicks Stop
    Stopped --> Streaming: New session or Restart
    Streaming --> SuspendedHost: Host OS sleep detected
    SuspendedHost --> Streaming: Host wakes & rebinds NIC/WASAPI
```

### 19.2 Pairing URL & Token Mechanics

- **URL Format:** `http://<LAN_IP>:<PORT>/#s=<session_id_b64u>&t=<join_token_b64u>`
  - `session_id`: 128-bit UUIDv4 encoded URL-safe Base64 (22 chars).
  - `join_token`: 256-bit cryptographically random secret (`rand::rngs::OsRng`) encoded URL-safe Base64 (43 chars).
- **Why URL Fragment (`#`)?** Per RFC 3986 / HTTP semantics, URL fragments are **never transmitted** in HTTP `GET /` request paths, server access logs, or `Referer` headers. The receiver SPA parses `#s=...&t=...` in JS memory, calls `history.replaceState(null, '', '/')`, and submits the token solely inside the WebSocket `JOIN` message.
- **QR Regeneration:** Clicking *Regenerate QR* mints a fresh `join_token`. Existing connected devices (which already received a per-device `device_token`) stay connected unless the host explicitly clicks *End Session & Rotate All*.
- **Device Identification & Reconnect:** Upon valid `JOIN`, the server issues a unique `device_id: u32` and `reconnect_token: String` (stored in `sessionStorage` on the phone). If Wi-Fi blips, the receiver reconnects automatically using `reconnect_token` without rescanning the QR code or re-entering the PIN.
- **Heartbeats & Liveness:** Receiver sends `CLIENT_METRICS` / `PING` every `3,000 ms`; host marks a device `Stale` at `6,000 ms` and evicts/closes the socket at `10,000 ms` of silence.
- **Host Network Change Recovery:** The NIC watcher polls `getifaddrs` every `2,000 ms` (or listens to Windows `NotifyIpInterfaceChange`). If the advertised IPv4 changes (DHCP renewal or Wi-Fi->Ethernet switch), the Axum listener (bound to `0.0.0.0:<PORT>`) continues accepting connections on the new IP while the desktop UI regenerates the QR code and notifies the host.

---

## 20. Communication Protocol Specification

### 20.1 End-to-End Protocol Sequence

```mermaid
sequenceDiagram
    participant Phone as Mobile Receiver (Browser)
    participant Host as Desktop Host (Axum + Rust)

    Note over Phone,Host: 1. QR Scan -> Static App Load (Plain HTTP)
    Phone->>Host: GET / HTTP/1.1
    Host-->>Phone: 200 OK (index.html, JS, opus-decoder.wasm)
    Phone->>Host: GET /api/session/public?s=...
    Host-->>Phone: 200 OK { active, pinRequired, profile, maxListeners }

    Note over Phone,Host: 2. User Tap -> WebSocket Upgrade & Auth
    Phone->>Host: GET /ws HTTP/1.1 Upgrade: websocket
    Host-->>Phone: 101 Switching Protocols (TCP_NODELAY=true)
    Phone->>Host: JSON: JOIN { protocolVersion: 1, sessionId, joinToken, pin?, nickname, userAgent }
    Host-->>Phone: JSON: JOIN_ACK { deviceId, reconnectToken, sessionState, audioConfig, groupDelayMs }

    Note over Phone,Host: 3. Fast Clock-Sync Burst (10x @ 50ms, then every 2s)
    loop SNTP Sync
        Phone->>Host: Binary: TIME_SYNC_REQ { clientSeq, t1Us }
        Host-->>Phone: Binary: TIME_SYNC_RESP { clientSeq, t1Us, t2Us, t3Us }
    end

    Note over Phone,Host: 4. Continuous Audio Broadcast (50 pkt/s @ 20ms)
    loop Every 20ms Frame
        Host-->>Phone: Binary Frame [0x01 Audio]: 20B Header + Raw Opus Payload (~320B)
    end

    Note over Phone,Host: 5. Telemetry & Control
    Phone->>Host: JSON: CLIENT_METRICS { rttMs, jitterMs, bufferMs, syncErrMs, manualCalMs }
    Host-->>Phone: JSON: SESSION_STATUS { state: paused or streaming or stopped, listenerCount }
```

### 20.2 HTTP REST Endpoints (Embedded Axum)

| Method & Path | Purpose | Auth Required | Response |
| :--- | :--- | :--- | :--- |
| `GET /` & `GET /assets/*` | Serve embedded receiver SPA, Web Worker, and `.wasm` decoder | None | Static bytes + `Cache-Control` |
| `GET /api/session/public?s=<sid>` | Check if session exists, whether PIN is required, and active audio profile | `session_id` match | `200 JSON` or `404` |
| `GET /api/health` | Local health probe for Tauri host / automated tests | Loopback / Local | `200 OK { uptimeSec, listeners }` |
| `GET /ws` | Upgrade to bidirectional WebSocket (Binary audio + JSON/Binary control) | Validated in `JOIN` frame within `3 s` | `101 Switching Protocols` |

### 20.3 Binary vs. JSON Framing Rationale

- **Audio & High-Frequency Time-Sync Packets (`WebSocket::Binary`):** Binary frames eliminate JSON serialization/parsing overhead and **avoid Base64's 33% bandwidth penalty** and string GC allocations in mobile JavaScript. Every incoming binary `ArrayBuffer` has a fixed `20-byte` header read via `DataView`, and the Opus slice is transferred directly to the Web Worker.
- **Control & Telemetry Messages (`WebSocket::Text` JSON):** Infrequent (`JOIN`, `JOIN_ACK`, `SESSION_STATUS`, `CLIENT_METRICS`, `ERROR`, `LEAVE`, `KICK`) messages (< 1 msg/sec/client) use compact, self-describing JSON for trivial debugging and schema evolution.

### 20.4 Binary Packet Format Specification (Protocol v1, Big-Endian)

All binary WebSocket frames share a common 4-byte prefix (`magic`, `version`, `msg_type`, `flags`):

#### Frame Type `0x01`: Audio Data Frame (`20-byte fixed header + variable Opus payload`)

| Byte Offset | Size | Field Name | Type | Description |
| :--- | :--- | :--- | :--- | :--- |
| `0..2` | 2 B | `magic` | `u16` | Constant `0x4D44` (`"MD"` for MDAS) |
| `2` | 1 B | `version` | `u8` | Protocol version (`0x01`) |
| `3` | 1 B | `msg_type` | `u8` | `0x01` = Opus Audio Frame; `0x02` = TimeSync Req; `0x03` = TimeSync Resp |
| `4` | 1 B | `flags` | `u8` | Bit 0: `is_silence_dtx`; Bit 1: `stream_discontinuity` (e.g., after pause/device switch) |
| `5` | 1 B | `profile_id` | `u8` | `0` = 48kHz/20ms/Stereo, `1` = 48kHz/10ms/Stereo, `2` = 48kHz/20ms/Mono |
| `6..8` | 2 B | `payload_len` | `u16` | Exact byte length of Opus payload (`0..=1500`); validated against frame length |
| `8..12` | 4 B | `seq` | `u32` | Strictly monotonic packet sequence number (wraps at $2^{32}$) |
| `12..20` | 8 B | `host_ts_us` | `u64` | Monotonic host capture timestamp in microseconds since session epoch |
| `20..(20+N)` | `N` B | `opus_payload` | `[u8]` | Single raw RFC 6716 Opus packet (~3–480 bytes depending on bitrate/DTX) |

#### Frame Type `0x02` (`TIME_SYNC_REQ`, 16 bytes) & `0x03` (`TIME_SYNC_RESP`, 32 bytes)

- **`0x02` (`TIME_SYNC_REQ`):** `[0..4 common header]`, `[4..8 client_seq: u32]`, `[8..16 t1_us: u64]`
- **`0x03` (`TIME_SYNC_RESP`):** `[0..4 common header]`, `[4..8 client_seq: u32]`, `[8..16 t1_us: u64]`, `[16..24 t2_us: u64]`, `[24..32 t3_us: u64]`

*(Using binary frames for `TIME_SYNC` avoids JSON.parse/stringify allocation jitter on the hot path of clock timestamping!)*

### 20.5 Protocol Error Codes

| Code | Name | Meaning | Client Action |
| :--- | :--- | :--- | :--- |
| `E1001` | `AUTH_INVALID_TOKEN` | Session ID or Join Token mismatch / expired | Prompt user to rescan QR code |
| `E1002` | `AUTH_PIN_REQUIRED` | Session requires a 4-digit PIN | Show PIN entry field |
| `E1003` | `AUTH_PIN_INVALID` | Incorrect PIN entered | Shake input; rate-limited (max 5 tries / 30 s) |
| `E1004` | `SESSION_FULL` | `max_receivers` limit reached | Display "Room is full" message |
| `E1005` | `DEVICE_KICKED` | Host manually removed this receiver | Stop audio, disable auto-reconnect |
| `E1006` | `SESSION_ENDED` | Host closed the streaming session | Stop audio, show Session Ended screen |
| `E1007` | `VERSION_MISMATCH` | Protocol major version incompatible | Prompt user to hard-refresh browser |
| `E1008` | `RATE_LIMITED` | Excessive messages or auth attempts | Exponential backoff |

---

## 21. Data Structures and Message Schemas

### 21.1 Shared Rust Definitions (`crates/mdas-protocol/src/lib.rs`)

```rust
use serde::{Deserialize, Serialize};

pub const PROTOCOL_MAGIC: u16 = 0x4D44;
pub const PROTOCOL_VERSION: u8 = 1;
pub const AUDIO_HEADER_LEN: usize = 20;
pub const MAX_OPUS_PAYLOAD_LEN: usize = 1500;

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryMsgType {
    AudioFrame = 0x01,
    TimeSyncReq = 0x02,
    TimeSyncResp = 0x03,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamState {
    Stopped,
    Streaming,
    Paused,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioStreamConfig {
    pub sample_rate_hz: u32,       // 48000
    pub channels: u8,              // 2
    pub frame_duration_ms: u16,    // 20 or 10
    pub bitrate_bps: u32,          // 128000
    pub recommended_group_delay_ms: u16, // 150 (or 250 when BT cal enabled)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ClientControlMsg {
    Join {
        protocol_version: u8,
        session_id: String,
        join_token: Option<String>,
        reconnect_token: Option<String>,
        pin: Option<String>,
        nickname: String,
        client_platform: String,
    },
    ClientMetrics {
        rtt_ms: f32,
        jitter_ms: f32,
        buffer_ms: f32,
        sync_error_ms: f32,
        manual_cal_ms: i16,
        reported_output_latency_ms: f32,
        dropped_late_frames: u32,
        muted: bool,
    },
    Leave,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ServerControlMsg {
    JoinAck {
        device_id: u32,
        reconnect_token: String,
        session_state: StreamState,
        audio_config: AudioStreamConfig,
        listener_count: u16,
    },
    SessionStatus {
        state: StreamState,
        listener_count: u16,
        audio_config: AudioStreamConfig,
    },
    SyncPulse {
        pulse_id: u32,
        target_host_ts_us: u64,
    },
    Error {
        code: String,
        message: String,
        fatal: bool,
    },
}
```

### 21.2 Matching TypeScript Interfaces (`apps/receiver-web/src/protocol/types.ts`)

```typescript
export const PROTOCOL_MAGIC = 0x4d44;
export const PROTOCOL_VERSION = 1;
export const AUDIO_HEADER_LEN = 20;

export type StreamState = 'stopped' | 'streaming' | 'paused';

export interface AudioStreamConfig {
  sampleRateHz: number;
  channels: number;
  frameDurationMs: number;
  bitrateBps: number;
  recommendedGroupDelayMs: number;
}

export interface DecodedAudioPacket {
  seq: number;
  hostTsUs: number;
  flags: number;
  profileId: number;
  opusPayload: ArrayBuffer; // Transferred to Web Worker
}

export type ServerControlMsg =
  | {
      type: 'JOIN_ACK';
      device_id: number;
      reconnect_token: string;
      session_state: StreamState;
      audio_config: AudioStreamConfig;
      listener_count: number;
    }
  | {
      type: 'SESSION_STATUS';
      state: StreamState;
      listener_count: number;
      audio_config: AudioStreamConfig;
    }
  | { type: 'SYNC_PULSE'; pulse_id: number; target_host_ts_us: number }
  | { type: 'ERROR'; code: string; message: string; fatal: boolean };
```

### 21.3 Example Control Payloads

```json
// Client -> Server: JOIN
{
  "type": "JOIN",
  "protocol_version": 1,
  "session_id": "9f8b2d1a-4c3e-4b2a-91d0-7a2e4c1b8e99",
  "join_token": "xK9pQ2vL8mN4rT7wY1zB5cD8fG0hJ3kM6nP9qR2sU5v",
  "pin": "4821",
  "nickname": "Sam's iPhone",
  "client_platform": "iOS 18 Safari"
}

// Server -> Client: JOIN_ACK
{
  "type": "JOIN_ACK",
  "device_id": 3,
  "reconnect_token": "rT7wY1zB5cD8fG0hJ3kM6nP9qR2sU5vxK9pQ2vL8mN4",
  "session_state": "streaming",
  "audio_config": {
    "sampleRateHz": 48000,
    "channels": 2,
    "frameDurationMs": 20,
    "bitrateBps": 128000,
    "recommendedGroupDelayMs": 150
  },
  "listener_count": 4
}
```

---

## 22. Security Architecture

Even on a private home or hotel LAN, the network itself must be treated as **partially untrusted** (roommates, guests, smart IoT devices, or neighboring Wi-Fi clients may share the subnet).

### 22.1 Security Controls

1. **Ephemeral Cryptographic Tokens + Constant-Time Verification:**
   - 256-bit `join_token` and `reconnect_token` generated via `OsRng` and compared using constant-time equality (`subtle::ConstantTimeEq`).
   - Unauthenticated WebSocket connections must send a valid `JOIN` frame within **3,000 ms** or be dropped immediately (prevents Slowloris socket exhaustion).
2. **Optional 4-Digit Session PIN & Brute-Force Protection:**
   - Per-IP rate limiter (`governor` / token bucket): max **5 failed PIN/token attempts per 30 seconds** per source IP, triggering temporary `60 s` cooldown.
3. **Host & Origin Validation:**
   - WebSocket upgrade validates that `Origin` header (when present) matches the server's bound LAN IP/mDNS hostname and port, blocking Cross-Site WebSocket Hijacking (CSWSH) from malicious internet tabs.
4. **Resource Exhaustion & Parser Hardening:**
   - Max WebSocket incoming message size capped at `4,096` bytes (clients never upload audio).
   - Max concurrent unauthenticated + authenticated TCP connections capped (`max_receivers + 8` grace slots, default max `25` receivers configurable up to `50`).
   - All binary header lengths strictly bounds-checked before slicing (`payload_len <= MAX_OPUS_PAYLOAD_LEN` and `AUDIO_HEADER_LEN + payload_len == frame.len()`).
5. **LAN Exposure Minimization:**
   - Zero directory traversal (`rust-embed` serves only compile-time allowlisted static files).
   - Audio is **never** written to disk and **never** transmitted outside the local LAN.
   - Zero telemetry, zero crash-reporting uploads, zero external URLs.

### 22.2 Honest Comparison: Plain HTTP MVP vs. Optional Local-CA HTTPS

| Threat Vector | Plain HTTP (`http://` + `ws://`) | Optional Local-CA HTTPS (`https://` + `wss://`) |
| :--- | :--- | :--- |
| **Unauthorized guest scanning or guessing URL** | **Mitigated** (256-bit token + PIN + kick + max limit) | **Mitigated** (same + TLS) |
| **Cross-site WebSocket hijacking from public web tab** | **Mitigated** (Origin check + same-origin LNA + token) | **Mitigated** |
| **Passive Wi-Fi eavesdropping (WPA2/WPA3 shared key)** | **Vulnerable** (unencrypted TCP stream on local subnet; WPA2/3 PTK encrypts over-the-air per station against outsiders, *not* against another client who knows the Wi-Fi PSK and runs ARP spoofing) | **Mitigated** (TLS 1.3 via `rustls` prevents LAN sniffing) |
| **Active MITM on LAN** | **Vulnerable** | **Mitigated** (trusted local CA) |
| **Onboarding Friction** | **Zero** (< 10 s QR scan) | **High** (manual Root CA profile trust on iOS/Android) |

---

## 23. Performance and Scalability Analysis

> **Important Note on Estimates:** All resource metrics below are **theoretical engineering estimates** derived from protocol math (RFC 6716 Opus frame sizes at 50 packets/sec) and typical Rust/Tokio/WebAssembly execution profiles. **Empirical benchmarks must be measured using the load-test harness in Section 27 before claiming production limits.**

### 23.1 Bandwidth Math: PCM vs. Opus

- **Uncompressed Stereo 48 kHz 16-bit PCM:**
  $$48,000\text{ Hz} \times 2\text{ ch} \times 16\text{ bits} = 1,536,000\text{ bps} = 192,000\text{ B/s}$$
- **Opus Stereo 48 kHz @ 128 kbps (20 ms frames = 50 pkt/s):**
  - Raw Opus payload: $128,000 / 8 / 50 = 320\text{ B/frame}$
  - MDAS header (`20 B`) + WebSocket server->client frame header (`4 B`) + TCP/IPv4 headers (`40 B` assuming no coalescing) = `64 B/packet` overhead.
  - Wire bandwidth per receiver: $(320 + 64) \times 50 \times 8 = \mathbf{153.6\text{ kbps}}$ (`~19.2 KB/s`) — **10× lower than raw PCM!**
  - During desktop silence (DTX active): payload drops to ~3–8 B, ~28 kbps wire keepalive.

### 23.2 Theoretical Scaling Analysis (2 to 50 Receivers)

| Receivers (`N`) | Host Opus Encodes/s | Host Outbound Packet Rate | Total Host Wire Bandwidth (Opus 128k) | Total Host Wire Bandwidth (Raw PCM Comparison) | Est. Desktop CPU (Modern 8-Core x86_64) | Est. Desktop RAM (Service + Buffers) | Feasibility Assessment |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **2** | `50` | `100 pkt/s` | `~0.31 Mbps` | `~3.1 Mbps` | `< 1.5%` (1 core equiv) | `~25 MB` (excl. WebView2) | Trivial on 2.4 GHz or 5 GHz Wi-Fi |
| **5** | `50` | `250 pkt/s` | `~0.77 Mbps` | `~7.9 Mbps` | `< 2.0%` | `~26 MB` | Ideal movie-night target; smooth even on 2.4 GHz |
| **10** | `50` | `500 pkt/s` | `~1.54 Mbps` | `~15.8 Mbps` | `< 3.0%` | `~28 MB` | Smooth on 5 GHz Wi-Fi; 2.4 GHz comfortable |
| **20** | `50` | `1,000 pkt/s` | `~3.07 Mbps` | `~31.5 Mbps` | `< 5.5%` | `~32 MB` | Smooth on 5 GHz Wi-Fi (Ethernet host strongly recommended) |
| **50** | `50` | `2,500 pkt/s` | `~7.68 Mbps` | `~78.8 Mbps` | `< 12–15%` | `~45 MB` | **Bottlenecked by Wi-Fi 802.11 MAC airtime & TCP ACK contention** unless host is Ethernet-wired + dual/tri-band AP; switch to 64–96 kbps profile recommended |

### 23.3 Primary Bottlenecks & Optimization Strategies

1. **Wi-Fi Airtime Contention (The Real Bottleneck Beyond 15–20 Clients):**
   - Total throughput (`7.7 Mbps` for 50 receivers) looks small on paper, but **2,500 small unicast packets/sec + 2,500 TCP ACKs/sec** over shared half-duplex Wi-Fi CSMA/CA consumes significant MAC airtime, especially if the host desktop is *also* on Wi-Fi (double airtime: Desktop -> AP -> 50 Phones).
   - **Mitigations:** Recommend Ethernet for desktop host when `N > 10`; offer 64 kbps Opus or 40 ms coalescing mode (halves packet rate to `25 pkt/s`) for large classrooms/groups.
2. **Zero-Copy Host Fan-Out:**
   - Single encoder writes into a pre-allocated reusable `Vec<u8>`, copies once into `bytes::Bytes`, and clones `Bytes` pointers (`Arc` refcount) to all `N` receiver tasks—zero payload duplication across sockets.
3. **Mobile CPU, GC & Battery Optimization:**
   - Decode in Web Worker with `Transferable` `ArrayBuffer` ownership transfer.
   - Throttle receiver UI diagnostics DOM re-renders to **2 Hz** (500 ms interval); never run continuous 60 fps canvas meters unless Diagnostics drawer is expanded.
   - Avoid creating temporary JS objects on the 50 Hz audio path (reuse a pre-allocated `DataView` and static typed arrays where possible).

---

## 24. Complete Repository Structure

```text
mdas/
├── ARCHITECTURE.md                  # Master architectural specification (this document)
├── Cargo.toml                       # Rust workspace manifest (resolver = "2")
├── crates/
│   ├── mdas-protocol/               # Shared binary packet pack/unpack, JSON schemas, error codes
│   ├── mdas-audio/                  # AudioCaptureSource trait, WASAPI loopback, rtrb, rubato, Opus encoder
│   ├── mdas-net/                    # getifaddrs NIC ranker, mDNS-sd companion, QR SVG generator
│   ├── mdas-server/                 # Embedded Axum HTTP/WS server, session manager, auth, fan-out, TimeSync
│   └── mdas-core/                   # Orchestrator combining capture, encoder, server, and telemetry snapshot
├── apps/
│   ├── desktop-tauri/               # Tauri v2 desktop shell (src-tauri + lightweight host dashboard UI)
│   │   ├── src-tauri/
│   │   └── src/
│   └── receiver-web/                # Mobile browser SPA (Vite + Preact + TS + WASM opus-decoder)
│       ├── public/                  # silent-loop.mp3, icons
│       ├── src/
│       │   ├── audio/               # AudioRenderer interface, LookAheadScheduler, WorkletRenderer, Worker bridge
│       │   ├── net/                 # WebSocket client, auto-reconnect, visibility handler
│       │   ├── sync/                # 4-timestamp SNTP engine, Min-RTT/Median filter, PI drift controller
│       │   ├── protocol/            # TS binary parser & control types matching mdas-protocol
│       │   └── ui/                  # JoinScreen, PlayerScreen, CalibrationSlider, DiagnosticsDrawer
│       └── vite.config.ts
├── tools/
│   └── bench-clients/               # Rust headless WS load simulator (simulates 5–50 receivers & measures jitter/drop)
└── docs/
    └── testing-runbooks/            # Acoustic clap measurement guide & real-device QA checklists
```

---

## 25. Module-by-Module Implementation Specification

### 25.1 Shared Protocol (`mdas-protocol`)
- **Responsibility:** Canonical wire format, binary header serialization/deserialization, protocol versioning, control message schemas, and error code constants.
- **Inputs / Outputs:** Raw `&[u8]` / `Bytes` <-> `AudioPacketRef`, `TimeSyncPacket`, `ClientControlMsg`, `ServerControlMsg`.
- **Dependencies:** `bytes`, `serde`, `serde_json`, `thiserror`.
- **Internal Components:** `codec.rs` (big-endian pack/unpack), `messages.rs`, `errors.rs`.
- **APIs:** `encode_audio_frame(&mut BytesMut, &AudioHeader, &[u8])`, `decode_binary_frame(&[u8]) -> Result<BinaryFrameRef, ProtocolError>`.
- **Data Structures:** `BinaryMsgType`, `AudioHeader`, `ClientControlMsg`, `ServerControlMsg`.
- **Error Handling:** Rejects truncated headers (`< 20 B`), invalid magic/version, or `payload_len` mismatch without panicking.
- **Performance:** Zero-allocation decode via slice borrowing.
- **Testing:** Property-based / round-trip fuzz tests on malformed/truncated byte slices.

### 25.2 Audio Capture & Encoder (`mdas-audio`)
- **Responsibility:** Capture OS system loopback audio, normalize/resample to 48 kHz stereo `f32`, synthesize silence on WASAPI idle, and encode once via `libopus`.
- **Inputs / Outputs:** OS audio device stream -> `tokio::sync::mpsc::Sender<EncodedAudioFrame>`.
- **Dependencies:** `wasapi` (Windows), `cpal` (future macOS/Linux), `rtrb`, `rubato`, `opus-codec`, `bytes`.
- **Internal Components:** `CaptureTrait`, `WinWasapiCapture`, `SilenceWatchdog`, `ChannelMixer`, `ResamplerStage`, `OpusEncoderStage`.
- **APIs:** `AudioPipeline::start(device_id, profile) -> Result<AudioPipelineHandle>`.
- **Data Structures:** `AudioProfile`, `PcmBlock { samples: Vec<f32>, host_ts_us: u64, discontinuity: bool }`, `EncodedAudioFrame`.
- **Error Handling:** Catches `AUDCLNT_E_DEVICE_INVALIDATED`, transitions to `ReinitBackoff`, re-binds default render device, sets `stream_discontinuity` flag on next frame.
- **Performance:** Lock-free `rtrb` between MMCSS audio thread and encoder thread; zero heap alloc on callback thread.
- **Testing:** Unit test silence synthesis, channel downmix (5.1 -> 2.0, mono -> 2.0), resampling ratio accuracy, and Opus encode->decode round-trip RMS check.

### 25.3 Network Discovery & QR (`mdas-net`)
- **Responsibility:** Discover physical LAN IPv4 interfaces, rank/filter virtual NICs, emit change events, run optional `mdns-sd`, and render pairing SVG QR codes.
- **Inputs / Outputs:** OS NIC list, port, `session_id`, `join_token` -> `Vec<NetworkInterfaceInfo>`, SVG string.
- **Dependencies:** `getifaddrs`, `mdns-sd` (optional feature), `qrcode`.
- **Internal Components:** `InterfaceFilter`, `NicWatcher`, `QrSvgRenderer`, `MdnsPublisher`.
- **APIs:** `discover_lan_interfaces() -> Vec<LanInterface>`, `render_pairing_qr_svg(url: &str) -> String`.
- **Error Handling:** Falls back gracefully if mDNS port 5353 is blocked; notifies host UI if zero physical LAN interfaces exist (e.g., Wi-Fi disconnected).
- **Performance:** Polls NIC list every 2 s off audio path (`< 0.1 ms`).
- **Testing:** Unit tests against mocked interface tables containing WSL `vEthernet`, Docker `br-`, WireGuard `wg0`, and `169.254.x.x`.

### 25.4 Embedded Server, Session & Fan-Out (`mdas-server`)
- **Responsibility:** Serve embedded static receiver assets, manage session auth/PIN/kicks, respond to `TIME_SYNC_REQ` immediately, and fan out `Bytes` audio packets over `TCP_NODELAY` WebSockets.
- **Inputs / Outputs:** `EncodedAudioFrame` stream + HTTP/WS connections -> Socket writes + `ServerTelemetrySnapshot`.
- **Dependencies:** `axum`, `tokio`, `tower-http`, `rust-embed`, `mdas-protocol`, `subtle`, `rand`.
- **Internal Components:** `StaticAssetRouter`, `SessionManager`, `RateLimiter`, `ReceiverRegistry`, `BroadcastDistributor`, `WsClientSession`.
- **APIs:** `MdasServer::spawn(bind_addr, rx_audio, session_cfg) -> ServerHandle`.
- **Data Structures:** `SessionState`, `ConnectedReceiver`, bounded `mpsc::Sender<Bytes>` (`cap = 12`).
- **Error Handling:** 3 s unauthenticated join timeout; drop-oldest queue overflow on slow Wi-Fi client; graceful close on kick/session end.
- **Performance:** `TCP_NODELAY = true`; `Bytes::clone()` zero-copy broadcast; `TIME_SYNC_REQ` stamped immediately at socket read (`Instant::now()`).
- **Testing:** Integration tests for token auth, PIN brute-force rate limiting, slow-client drop-oldest isolation, and kick eviction.

### 25.5 Desktop Host Shell (`desktop-tauri`)
- **Responsibility:** Native Tauri v2 window, tray lifecycle, binding `mdas-core` commands/events to the host dashboard UI.
- **Inputs / Outputs:** User clicks (Start/Pause/Stop, NIC select, Device select, Kick, Regen QR) <-> `HostDashboardState`.
- **Dependencies:** `tauri = "2"`, `mdas-core`.
- **APIs:** Tauri IPC commands (`start_stream`, `stop_stream`, `set_pin`, `kick_receiver`, `regenerate_qr`, `select_nic`).
- **Error Handling:** Displays non-fatal banners for firewall reminder, missing audio device, or no active LAN interface.
- **Performance:** Throttled 4 Hz state pushes to WebView2.

### 25.6 Receiver Networking & Recovery (`receiver-web/src/net`)
- **Responsibility:** Manage WebSocket connection, `JOIN` auth via `#` fragment token, heartbeat, exponential backoff reconnect, and `visibilitychange` recovery.
- **Inputs / Outputs:** Server WS binary/text frames <-> `AudioPipeline`, `TimeSyncEngine`, UI store.
- **APIs:** `ReceiverClient.connect()`, `sendMetrics()`, `leave()`.
- **Error Handling:** Distinguishes fatal errors (`E1001`, `E1005`, `E1006` -> stop retrying) from transient socket drops (`1006` -> reconnect `250 ms -> 500 ms -> 1 s -> 2 s -> 5 s max`).
- **Testing:** Mock WebSocket reconnect & fatal error state-machine tests.

### 25.7 Receiver WASM Decode Worker (`receiver-web/src/audio/decode.worker.ts`)
- **Responsibility:** Run self-hosted `opus-decoder.wasm` off the main thread, invoke Opus PLC on sequence gaps, transfer `Float32Array` PCM back zero-copy.
- **Inputs / Outputs:** `{ seq, hostTsUs, opusPayload: ArrayBuffer }` -> `{ seq, hostTsUs, pcmL: Float32Array, pcmR: Float32Array }`.
- **Error Handling:** Resets decoder state cleanly on `stream_discontinuity` flag; logs/drops corrupt Opus frames without crashing worker.
- **Testing:** Decode known pre-encoded Opus test vectors and verify output sample counts & non-NaN bounds.

### 25.8 Receiver Sync & Playback Engine (`receiver-web/src/sync` & `src/audio`)
- **Responsibility:** Maintain SNTP clock offset (`N=21` min-RTT/median filter), anchor `AudioContext.getOutputTimestamp()`, execute 3-tier `playbackRate` drift controller, manage `GainNode` volume/mute, and drive silent `<audio>` + `MediaSession` background anchor.
- **Inputs / Outputs:** Decoded PCM frames + `TIME_SYNC_RESP` + user `manualCalMs` -> hardware audio output.
- **APIs:** `SyncEngine.onTimeSyncResp()`, `AudioScheduler.pushFrame()`, `AudioScheduler.setCalibrationMs()`, `AudioScheduler.setVolume()`.
- **Performance:** Zero main-thread polling faster than 25 ms look-ahead; reuses single `AudioContext`.
- **Testing:** Deterministic unit tests for SNTP outlier rejection with simulated 150 ms asymmetric Wi-Fi spikes, and PI drift controller convergence tests.

---

## 26. Testing Strategy

### 26.1 Unit Testing

| Module | Unit Test Coverage |
| :--- | :--- |
| **`mdas-protocol`** | Round-trip binary pack/unpack; truncated/oversized header rejection (`payload_len > 1500`); magic/version mismatch handling; JSON `ClientControlMsg` / `ServerControlMsg` serde edge cases. |
| **`mdas-audio`** | Synthetic 440 Hz sine wave -> `rubato` resample (44.1k->48k, 96k->48k) -> 5.1-to-2.0 downmix -> `opus-codec` encode -> decode RMS correlation (`> 0.99`); WASAPI silence watchdog continuity without timestamp drift. |
| **`mdas-net`** | `InterfaceFilter` unit tests mocking Windows/Linux NICs (`vEthernet (WSL)`, `docker0`, `br-abc`, `wg0`, `169.254.x.x`, physical `Wi-Fi` & `Ethernet`); QR SVG valid XML output. |
| **`mdas-server`** | Constant-time token auth; PIN rate limiter (`5 fails / 30 s`); `JOIN` timeout (`3 s`); slow-consumer bounded `mpsc` drop-oldest verification without blocking fast mock clients. |
| **`receiver-web/sync`** | 4-timestamp SNTP filter fed with synthetic asymmetric 120 ms downlink spikes (verify min-RTT quartile rejects spike); 3-tier PI drift controller convergence from `+25 ms` error to `< 2 ms` within `5 s` without exceeding `±0.5%` rate. |

### 26.2 Integration Testing

1. **Automated Loopback Server + Headless Client:** Spin up `mdas-server` on `127.0.0.1:0` with synthetic sine generator -> connect `tools/bench-clients` -> assert `seq` monotonicity, zero decode errors, and SNTP clock offset `< 1 ms` on loopback.
2. **Playwright + Chromium Web Receiver E2E:** Launch `mdas-server` -> open `http://127.0.0.1:<PORT>/#s=...&t=...` in headless Chromium -> click Join -> verify Worker WASM loads, WebSocket enters `JOIN_ACK`, `AudioContext` transitions to `running`, and `CLIENT_METRICS` reports healthy buffer.
3. **Fault Injection:**
   - Pause/Resume host stream mid-playback; verify `stream_discontinuity` handled without audible pops.
   - Change Windows default audio device mid-stream; verify `AUDCLNT_E_DEVICE_INVALIDATED` auto-recovery within `< 1 s`.
   - Drop receiver WebSocket via `tc`/mock close; verify automatic reconnect via `reconnect_token` within `< 2 s`.

### 26.3 Real-World Hardware & Network Test Matrix

| Test Dimension | Scenarios Required Before Release |
| :--- | :--- |
| **Single-Device Platforms** | Windows 11 host -> 1× Android Chrome (Android 12/14/15); Windows 11 host -> 1× iOS Safari (iOS 17/18). |
| **Multi-Device Heterogeneous** | 3× Android + 2× iPhone simultaneously; verify independent volume/mute and kick controls. |
| **Wi-Fi Topologies** | 5 GHz Wi-Fi 6 router; 2.4 GHz legacy router; Ethernet-wired desktop + Wi-Fi phones; Windows Mobile Hotspot direct AP. |
| **Offline WAN Test** | Unplug router WAN Ethernet cable completely; verify zero external requests (DevTools Network tab) and successful iOS/Android "Stay Connected" handling. |
| **Client Isolation Test** | Enable router "Guest Network / AP Isolation"; verify clear timeout diagnostic and hotspot fallback instructions. |
| **Bluetooth Earphones** | Apple AirPods (AAC on iOS & SBC on Android), Sony/Samsung TWS (AAC/SBC), low-cost SBC earbuds, plus 1 wired 3.5 mm phone. |
| **Power & Lifecycle** | Lock iPhone screen for 60 s; lock Android screen for 5 min; switch apps and return; sleep/wake Windows host. |

### 26.4 Acoustic Ground-Truth End-to-End Latency & Sync Measurement Procedure

Network timestamps (`TIME_SYNC`) cannot see OS audio mixer buffers or Bluetooth A2DP radio encoding delays. True acoustic ground truth **must** be measured physically:

1. **Test Signal:** Desktop plays a sharp 1 kHz 5 ms click pulse repeated every `1.000 s` (followed by silence, or a studio metronome track).
2. **Physical Setup:** Place the desktop's reference speaker (or wired reference output) and the earbuds/speakers of Phone A (iOS) and Phone B (Android) equidistant (`~5 cm`) from a calibrated USB measurement microphone (or second recording laptop/phone running Audacity / WAV recorder at 48 kHz).
3. **Capture:** Record `30 seconds` of combined room audio (30 click cycles) into a single lossless WAV file.
4. **Analysis (Cross-Correlation Script):**
   - Measure $\Delta t_{\text{host}\rightarrow\text{A}}$ and $\Delta t_{\text{host}\rightarrow\text{B}}$ in milliseconds between host impulse peak and each phone's acoustic impulse peak.
   - **End-to-End Latency:** $\text{Mean}(\Delta t_{\text{host}\rightarrow\text{phone}})$ across 30 clicks.
   - **Inter-Device Synchronization Error:** $|\Delta t_{\text{host}\rightarrow\text{A}} - \Delta t_{\text{host}\rightarrow\text{B}}|$ (mean, P95, and max drift over time).
   - Repeat both **before** calibration (`manualCal = 0`) and **after** calibration to verify real-world ±15–35 ms Bluetooth sync targets.

---

## 27. Benchmarking Strategy

### 27.1 Headless Load & Scaling Harness (`tools/bench-clients`)

A standalone Rust Tokio CLI tool simulating `N = 2, 5, 10, 20, 50` concurrent WebSocket receivers over both loopback and a real second LAN machine over Wi-Fi:
- Each virtual client performs full `JOIN` handshake, runs the 4-timestamp SNTP loop, verifies every binary header & `seq` gap, decodes Opus payloads (optional `--decode` flag), and logs arrival jitter (`max_interarrival_ms - 20 ms`).
- Optional `--slow-clients <K>` flag pauses socket reads on `K` simulated receivers to verify zero head-of-line impact on the remaining `N - K` healthy receivers.

### 27.2 Target Metrics & Instrumentation

| Metric | Measurement Source | Acceptance Target (Pending Empirical Run) |
| :--- | :--- | :--- |
| **Host Capture-to-Socket Latency** | `host_send_us - host_capture_us` histogram in `mdas-core` | P99 `< 30 ms` (20 ms Opus profile) |
| **Desktop CPU & RSS Memory** | Windows Performance Monitor / `sysinfo` during 30-min 10-client run | `< 5%` total CPU (8-core), `< 80 MB` RSS |
| **Receiver Arrival Jitter (5 GHz)** | `tools/bench-clients` arrival delta P95 / P99 | P99 `< 25 ms` (absorbed by `150 ms` buffer) |
| **Slow-Client Isolation** | Fast-client P99 jitter while 2 slow clients drop 100% reads | Zero increase (`< 1 ms` delta) in fast-client jitter |
| **Reconnect Recovery Time** | Timestamp from simulated Wi-Fi drop restore to first scheduled PCM frame | `< 2,000 ms` |
| **Mobile Battery Drain** | 1-hour playback test on physical iPhone & Android battery telemetry | `< 8–12%`/hour (screen dimmed/off on Android) |

---

## 28. Development Roadmap

Riskiest browser/OS assumptions are validated upfront in **Milestone 0 (POC Phase)** before full application scaffolding.

### Milestone 0: Critical Feasibility POCs (Validate Riskiest Assumptions First)
- **Objective:** Empirically verify ambiguous browser/OS behaviors on real iOS and Android devices over plain `http://<LAN-IP>`.
- **Experiments:**
  - **POC-1 (`getOutputTimestamp` & `AudioBufferSourceNode` Precision):** Verify `getOutputTimestamp()` granularity and continuous 20 ms `AudioBufferSourceNode` gapless playback over 30 minutes on iOS Safari & Android Chrome over plain HTTP.
  - **POC-2 (Bluetooth `outputLatency` Reporting):** Measure `audioCtx.outputLatency` values across iOS Safari and Android Chrome with AirPods & SBC earbuds vs. acoustic click truth.
  - **POC-3 (iOS Lock-Screen & Silent Switch):** Compare `<audio src="silent-loop.mp3">` anchor vs. `createMediaStreamDestination() -> <audio>.srcObject` on plain HTTP iOS Safari under hardware mute switch and 5-minute screen lock.
- **Acceptance Criteria:** Written empirical report confirming exact iOS/Android behavior; adjust `AudioRenderer` or iOS UX guidance if POC-3 reveals screen-lock WebSocket termination threshold.

### Milestone 1: LAN Hosting Proof of Concept
- **Objective:** Desktop Rust/Axum server hosts embedded web page accessible from phone via QR code with router WAN unplugged.
- **Modules:** `mdas-net`, `mdas-server`, minimal `receiver-web`.
- **Tasks:** Implement `getifaddrs` NIC filter, SVG QR generator, `rust-embed` asset serving, offline WAN test.
- **Acceptance Criteria:** Phone camera scans QR -> opens page in `< 3 s` on iOS Safari and Android Chrome with internet disconnected.
- **Potential Blockers:** Windows Defender Firewall blocking port `8765`; AP Isolation on test router.

### Milestone 2: Device Pairing & Session Management
- **Objective:** Full session lifecycle, `#` fragment token auth, optional 4-digit PIN, nickname registration, and live host device list.
- **Modules:** `mdas-protocol`, `mdas-server`, `desktop-tauri`, `receiver-web`.
- **Acceptance Criteria:** Invalid token/PIN rejected (`E1001`/`E1003`), rate limit blocks >5 bad PINs, host sees connected device count and can kick a phone.

### Milestone 3: Basic Audio Transmission (Windows -> Android Chrome)
- **Objective:** Capture Windows WASAPI loopback, encode Opus once, stream over `ws://`, decode in WASM Web Worker, play on Android Chrome.
- **Modules:** `mdas-audio`, `mdas-server`, `receiver-web/audio`.
- **Acceptance Criteria:** Clean stereo audio plays continuously on Android Chrome over Bluetooth earphones with silence-watchdog active and zero crashes on Windows device switch.

### Milestone 4: iOS Safari Compatibility & Resilience
- **Objective:** Validate and tune WASM worker, user-gesture unlock, silent `<audio>` anchor, `MediaSession`, and `visibilitychange` recovery on physical iPhone(s).
- **Modules:** `receiver-web/audio`, `receiver-web/net`.
- **Acceptance Criteria:** Zero `decodeAudioData` reliance; plays cleanly on iOS Safari with hardware mute switch verified per POC-3 findings; recovers cleanly from tab switch.

### Milestone 5: Multi-Device Distribution & Backpressure
- **Objective:** Stream simultaneously to 5+ phones (mixed iOS/Android) with single-encode `Bytes` fan-out and slow-client drop-oldest isolation.
- **Modules:** `mdas-server`, `tools/bench-clients`.
- **Acceptance Criteria:** 10 real/simulated clients show zero audio stalls on healthy phones when 1 phone walks to edge of Wi-Fi range.

### Milestone 6: Distributed Audio Synchronization
- **Objective:** Implement 4-timestamp SNTP, `N=21` min-RTT/median filter, `getOutputTimestamp()` anchor, 3-tier `playbackRate` PI controller, and `±250 ms` BT calibration slider.
- **Modules:** `mdas-server`, `receiver-web/sync`.
- **Acceptance Criteria:** Acoustic click test (Section 26.4) achieves **≤ ±15 ms** (wired) and **≤ ±35 ms** (calibrated Bluetooth) across iOS + Android over 30 minutes without audible drift or pitch warble.

### Milestone 7: Reliability & Network Recovery
- **Objective:** Harden WASAPI invalidation, Windows sleep/wake, host NIC/IP changes, receiver auto-reconnect, and rate limiting.
- **Modules:** `mdas-audio`, `mdas-net`, `mdas-server`, `receiver-web`.
- **Acceptance Criteria:** All fault-injection tests (Section 26.2) recover automatically in `< 2 s` without requiring app restart.

### Milestone 8: Performance Optimization & Scaling Benchmarks
- **Objective:** Profile allocations, verify `TCP_NODELAY`, run 2/5/10/20/50 client benchmarks (`tools/bench-clients`), optimize mobile battery/DOM throttling.
- **Modules:** All crates + `tools/bench-clients`.
- **Acceptance Criteria:** Benchmarks recorded and verified against Section 27.2 targets; zero unbounded memory growth over 2-hour soak test.

### Milestone 9: Product Polish, System Tray & Post-MVP Groundwork
- **Objective:** Final dark-room UI, Tauri system tray, diagnostics drawer, host lip-sync offset tip, security audit, and documentation.
- **Modules:** `desktop-tauri`, `receiver-web`, `docs/`.
- **Acceptance Criteria:** Full Phase H checklist passed across Windows host + iOS + Android release candidates.

---

## 29. Risks, Limitations and Mitigation

| Risk / Limitation | Severity | Likelihood | Mitigation Strategy |
| :--- | :--- | :--- | :--- |
| **iOS Safari suspends plain-HTTP JS/WS on prolonged screen lock** | High | High | Mitigate via `<audio>` session anchor + `MediaSession` + fast foreground reconnect; display clear iOS *"Keep screen open/dimmed"* tip; offer Post-MVP HTTPS (`audioSession` + `WakeLock`); **trigger for Future Native iOS App** if prolonged pocket-locked playback becomes a primary requirement. |
| **Unexposed Bluetooth A2DP latency (`120–300 ms`) causes echo between different earphone brands** | High | High | Seed from `AudioContext.outputLatency` (works on Android Chrome), default `D_group = 250 ms` when BT cal active, provide intuitive `±250 ms` slider + presets + Post-MVP Clap-Pulse helper. |
| **Windows Defender Firewall silently blocks inbound phone connections on `Public` Wi-Fi profile** | High | Medium | Host onboarding banner + 1-click "Check Firewall / Open Port" helper + signed installer rule; warn if Windows network profile is set to `Public`. |
| **Router AP / Client Isolation (Hotels, Campus, Guest Wi-Fi) blocks LAN peer traffic** | Medium | Medium | Detect zero inbound traffic after QR scan, show diagnostic explanation, and provide 1-click guide to use **Windows Mobile Hotspot**. |
| **Windows `opus-codec` build requires CMake + MSVC C++ Build Tools** | Low | Medium | Document toolchain in repo setup + CI; maintain `rusty-opus` compatibility behind a Cargo feature flag as pure-Rust fallback. |
| **Wi-Fi 2.4 GHz airtime contention degrades beyond ~15–20 receivers** | Medium | Medium | Recommend 5 GHz Wi-Fi + Ethernet host; add 64 kbps / 40 ms coalescing profile for large rooms. |
| **Android mDNS `.local` inconsistency** | Low | High | Never rely on `.local` in primary QR; always encode filtered IPv4 (`192.168.x.x`). |

### Explicit Trigger Criteria for Future Native Mobile Apps (Post-MVP Evaluation)
Per Constraint 4.2, native iOS/Android apps are **not** part of the initial product. A native companion app should only be introduced later if empirical testing in **POC-3 / Milestone 4** proves that:
1. Users require multi-hour iOS background playback with the phone locked in a pocket (which iOS WebKit strictly restricts over plain HTTP), **or**
2. Users require sub-50 ms wired/low-latency UDP/QUIC streaming bypassing browser TCP and `AudioContext` mixer buffers.

---

## 30. Future Enhancements

1. **Optional Local Root CA HTTPS Mode (`rcgen` + `rustls`):** Generates a per-host Root CA downloadable via QR for household devices; unlocks `AudioWorkletNode`, `navigator.audioSession.type = 'playback'`, `navigator.wakeLock`, `WebCodecs`, and Android WebAPK PWA install—using the exact same `isSecureContext`-aware frontend.
2. **macOS & Linux Host Builds:** Activate `cpal` Core Audio Process Taps (`AudioHardwareCreateProcessTap`, macOS 14.6+) and PipeWire Monitor Streams (`cpal-pipewire`) behind the existing `AudioCaptureSource` trait.
3. **Windows Per-Application Audio Isolation:** Use Windows 11 `AUDIOCLNT_ACTIVATION_TYPE_PROCESS_LOOPBACK` so hosts can stream *only* VLC/Chrome while keeping Discord calls or OS dings private.
4. **Acoustic Mic Auto-Calibration (HTTPS Mode):** One-tap 3-second chirp routine using `getUserMedia` to measure each phone's exact Bluetooth A2DP + speaker delay automatically.
5. **Adaptive Bitrate (ABR):** Dynamically scale Opus bitrate (`128 -> 96 -> 64 kbps`) when Wi-Fi queue drops spike across multiple listeners.
6. **Optional Native Receiver Companion (iOS/Android):** Built against the exact same `mdas-protocol` v1 specification (plus optional UDP/QUIC transport extension) for power users needing locked-pocket background playback.

---

## 31. Technical Decision Records

| ID | Decision | Status | Context & Rationale | Trade-offs & References |
| :--- | :--- | :--- | :--- | :--- |
| **TDR-001** | **Plain HTTP (`http://` + `ws://`) as MVP Default, with Optional Local-CA HTTPS Upgrade** | Ratified | Self-signed TLS breaks `wss://` on iOS Safari (`OSStatus -9807`); mandatory custom Root CAs ruin zero-friction onboarding; public CAs cannot sign offline RFC 1918 IPs. | Forfeits `[SecureContext]` APIs (`AudioWorklet`, `audioSession`, `WakeLock`, PWA) in default mode; mitigated by progressive `isSecureContext` architecture. |
| **TDR-002** | **Tauri v2 + Rust (`Tokio` + `Axum 0.8` + `rust-embed`) for Desktop Host** | Ratified | Eliminates Electron's ~150+ MB Chromium overhead; provides real-time safe audio FFI, single-binary asset embedding, and system tray support. | Requires WebView2 on Windows (pre-installed on Win 10/11). |
| **TDR-003** | **WebSockets (`ws://` Binary, `TCP_NODELAY`) over WebRTC & WebTransport** | Ratified | WebRTC and WebTransport both strictly require `[SecureContext]` (HTTPS) and fail on plain `http://192.168.x.x`; WebRTC hides NetEQ jitter buffering needed for multi-device group sync. | TCP retransmission jitter absorbed by 150 ms jitter buffer and server drop-oldest queues. |
| **TDR-004** | **Single-Pass `libopus` Encoding (`opus-codec`) -> `bytes::Bytes` Fan-Out** | Ratified | Reduces bandwidth 10× vs. raw PCM (`153.6 kbps` vs `1,536 kbps`); `O(1)` host encoding via `Arc`-backed `Bytes` avoids `O(N)` CPU scaling. | Requires `cmake` + MSVC C++ tools on Windows (`rusty-opus` fallback noted); stagnant `audiopus` rejected. |
| **TDR-005** | **WASM `opus-decoder` in Web Worker over Native `decodeAudioData()` & `WebCodecs`** | Ratified | iOS Safari `decodeAudioData()` has fragmented Opus container support; `WebCodecs` requires HTTPS. WASM `libopus` runs identically on iOS & Android over plain HTTP. | ~120 KB one-time local WASM fetch; ~2–4% single mobile core CPU. |
| **TDR-006** | **Look-Ahead `AudioBufferSourceNode` Scheduler (Plain HTTP) + `AudioWorklet` (HTTPS)** | Ratified | `AudioWorklet` is `[SecureContext]`-only. `AudioBufferSourceNode.start(when)` + `playbackRate` works on plain HTTP in both iOS Safari and Android Chrome. | Creates 50 `AudioBufferSourceNode`s/sec; cheap in modern JS engines, reversible/coalescable to 40 ms if profiled hot. |
| **TDR-007** | **Snapcast-Style 4-Timestamp SNTP + Min-RTT/Median Filter (`N=21`) + 3-Tier PI Drift Control** | Ratified | Crystal oscillators drift 20–100 ppm; Wi-Fi exhibits asymmetric jitter spikes. Min-RTT quartile + median filter isolates true clock offset; `±0.5%` rate control avoids clicks. | Requires continuous 2 s ping exchange (`< 1 kbps`). |
| **TDR-008** | **Explicit `outputLatency` Probe + Manual `±250 ms` BT Calibration Slider** | Ratified | iOS Safari does not reliably expose Bluetooth A2DP hardware delay (`120–300 ms`) to Web Audio. Honest user calibration achieves `±15–35 ms` group sync without false promises. | Requires 5-second manual slider adjustment when mixing heterogeneous BT earbuds. |
| **TDR-009** | **`getifaddrs` Filtered Physical IPv4 for QR URL + Optional `mdns-sd` Companion** | Ratified | `UdpSocket::connect("8.8.8.8")` misroutes on VPNs/offline LANs; Android Chrome `.local` mDNS resolution is inconsistent across OEMs. | QR updates automatically if host DHCP IP changes mid-session. |
| **TDR-010** | **WASAPI Shared Loopback with Silence Watchdog & `DEVICE_INVALIDATED` Recovery** | Ratified | WASAPI loopback emits 0 packets during silence and invalidates handles on output switch/sleep; dedicated `AudioCaptureSource` trait cleanly isolates macOS/Linux backends. | Windows-first MVP; macOS 14.6+ CoreAudio Tap and Linux PipeWire follow cleanly. |
| **TDR-011** | **Vite + Preact + TypeScript over Next.js / React** | Ratified | Next.js SSR/RSC runtime is dead weight for a static local SPA embedded in Rust. Preact cuts UI runtime to ~4 KB gzipped with zero CDN calls. | Minimal UI widget ecosystem needed (custom dark-room player). |
| **TDR-012** | **256-bit Join Token in URL `#` Fragment + Optional 4-Digit PIN** | Ratified | URL fragments never leak to HTTP access logs or `Referer` headers; combined with Origin validation and rate limiting, blocks unauthorized LAN/CSWSH access. | Unencrypted over plain HTTP LAN; mitigated by Optional HTTPS Mode for untrusted public Wi-Fi. |

---

## 32. Official Documentation and References

*(Research verified on `2026-12-12`)*

### Browser, Web Audio & Platform Specifications
- **MDN Secure Contexts:** https://developer.mozilla.org/en-US/docs/Web/Security/Secure_Contexts
- **MDN Web Audio API (`AudioContext`, `AudioBufferSourceNode`, `getOutputTimestamp`, `outputLatency`):** https://developer.mozilla.org/en-US/docs/Web/API/Web_Audio_API
- **MDN `BaseAudioContext.audioWorklet` (`[SecureContext]`):** https://developer.mozilla.org/en-US/docs/Web/API/BaseAudioContext/audioWorklet
- **MDN `AudioContext.outputLatency`:** https://developer.mozilla.org/en-US/docs/Web/API/AudioContext/outputLatency
- **MDN `WebCodecs AudioDecoder` (`[SecureContext]`):** https://developer.mozilla.org/en-US/docs/Web/API/AudioDecoder
- **MDN `WebSockets API`:** https://developer.mozilla.org/en-US/docs/Web/API/WebSockets_API
- **MDN `RTCPeerConnection` (`[SecureContext]`):** https://developer.mozilla.org/en-US/docs/Web/API/RTCPeerConnection
- **MDN `WebTransport` (`[SecureContext]`):** https://developer.mozilla.org/en-US/docs/Web/API/WebTransport
- **MDN `MediaSession API`:** https://developer.mozilla.org/en-US/docs/Web/API/Media_Session_API
- **W3C Audio Session API Specification (`[Exposed=Window, SecureContext]`):** https://w3c.github.io/audio-session/
- **MDN Progressive Web Apps & Installability:** https://developer.mozilla.org/en-US/docs/Web/Progressive_web_apps/Guides/Making_PWAs_installable
- **Chrome Developers — Local Network Access (LNA):** https://developer.chrome.com/blog/local-network-access
- **Chrome Platform Status — Local Network Access & WebSockets:** https://chromestatus.com/feature/5152728072060928
- **Apple Developer TN3179 — Understanding Local Network Privacy:** https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy
- **Apple Support — Trust Manually Installed Certificate Profiles in iOS:** https://support.apple.com/en-us/102390

### Audio Codecs, Capture & Synchronization Standards
- **IETF RFC 6716 — Definition of the Opus Audio Codec:** https://datatracker.ietf.org/doc/html/rfc6716
- **Opus Official Documentation (`libopus`):** https://opus-codec.org/docs/
- **Microsoft Learn — WASAPI Loopback Recording:** https://learn.microsoft.com/en-us/windows/win32/coreaudio/loopback-recording
- **Microsoft Learn — Recovering from an Invalid-Device Error (`AUDCLNT_E_DEVICE_INVALIDATED`):** https://learn.microsoft.com/en-us/windows/win32/coreaudio/recovering-from-an-invalid-device-error
- **Apple Developer — `AudioHardwareCreateProcessTap` (Core Audio):** https://developer.apple.com/documentation/coreaudio/audiohardwarecreateprocesstap(_:_:)
- **PipeWire Documentation:** https://docs.pipewire.org/
- **Snapcast Time Synchronization & Drift Correction Reference:** https://github.com/badaix/snapcast/blob/master/doc/player_setup.md

### Networking & Protocol Standards
- **IETF RFC 6455 — The WebSocket Protocol:** https://datatracker.ietf.org/doc/html/rfc6455
- **IETF RFC 6762 — Multicast DNS (mDNS):** https://datatracker.ietf.org/doc/html/rfc6762
- **IETF RFC 6763 — DNS-Based Service Discovery (DNS-SD):** https://datatracker.ietf.org/doc/html/rfc6763
- **IETF RFC 5905 — Network Time Protocol v4 (4-Timestamp Offset Math):** https://datatracker.ietf.org/doc/html/rfc5905

### Rust, Desktop & Frontend Crates / Libraries
- **Tauri v2 Documentation:** https://v2.tauri.app/
- **Tokio Async Runtime Documentation:** https://tokio.rs/tokio/tutorial
- **Axum Web Framework (`0.8`) Documentation:** https://docs.rs/axum/latest/axum/
- **CPAL (Cross-Platform Audio Library):** https://docs.rs/cpal/latest/cpal/
- **`wasapi` Crate Documentation:** https://docs.rs/wasapi/latest/wasapi/
- **`rtrb` Lock-Free Ring Buffer Crate:** https://docs.rs/rtrb/latest/rtrb/
- **`rubato` Audio Resampler Crate:** https://docs.rs/rubato/latest/rubato/
- **`opus-codec` / `rusty-opus` Crates:** https://crates.io/crates/opus-codec
- **`getifaddrs` & `mdns-sd` Crates:** https://docs.rs/getifaddrs/latest/getifaddrs/ , https://docs.rs/mdns-sd/latest/mdns_sd/
- **`wasm-audio-decoders` (`opus-decoder`):** https://github.com/eshaz/wasm-audio-decoders
- **Preact & Vite Documentation:** https://preactjs.com/ , https://vite.dev/
