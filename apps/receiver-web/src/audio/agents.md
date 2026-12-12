# `apps/receiver-web/src/audio/` — Receiver Audio Decode, Playback & iOS Anchor

## Purpose & Boundaries
Owns client-side WASM Opus decoding (`OpusDecoderWebWorker`), Web Audio playback scheduling (`AudioRenderer` / `LookAheadBufferRenderer`), Gain/Mute control, and iOS background/silent-switch anchoring.

## Inventory
- `decoder.ts` — Thin wrapper over `opus-decoder`'s `OpusDecoderWebWorker`.
- `renderer.ts` — `AudioRenderer` interface and plain-HTTP-compatible `LookAheadBufferRenderer` using `AudioBufferSourceNode`.
- `iosAnchor.ts` — User-gesture-started looping silent `<audio>` element, `navigator.mediaSession`, and optional HTTPS `navigator.audioSession`.

## Invariants
- Reuse a single `AudioContext` instance across the session (iOS Safari limits concurrent contexts).
- Initialize/resume `AudioContext` and `<audio>` anchor strictly inside a direct user click/tap handler.
- All code must run cleanly when `window.isSecureContext === false`.

## Verification
- `npx tsc --noEmit`
