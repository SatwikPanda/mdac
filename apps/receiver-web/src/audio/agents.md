# `apps/receiver-web/src/audio/` — Receiver Audio Decode, Playback & iOS Anchor

## Purpose & Boundaries
Owns client-side WASM Opus decoding (`OpusDecoderWebWorker`), Web Audio playback scheduling (`AudioRenderer` / `LookAheadBufferRenderer`), Gain/Mute control, and iOS background/silent-switch anchoring.

## Inventory
- `opus.worker.ts` — Dedicated Vite-bundled Web Worker hosting WASM `OpusDecoder`.
- `decoder.ts` — Main-thread Web Worker RPC wrapper with zero-copy `Transferable` buffers and error tracking.
- `renderer.ts` — `AudioRenderer` interface and plain-HTTP-compatible `LookAheadBufferRenderer` using 40 ms PCM coalescing into `AudioBufferSourceNode` with smoothed playout lead slewing.
- `iosAnchor.ts` — iOS-only silent `<audio>` loop, `navigator.mediaSession`, and optional HTTPS `navigator.audioSession`.

## Invariants
- Reuse a single `AudioContext` instance across the session (iOS Safari limits concurrent contexts).
- Initialize/resume `AudioContext` and `<audio>` anchor strictly inside a direct user click/tap handler.
- All code must run cleanly when `window.isSecureContext === false`.

## Verification
- `npx tsc --noEmit`
