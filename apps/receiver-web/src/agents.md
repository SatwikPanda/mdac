# `apps/receiver-web/src/` — Receiver Application Source

## Purpose & Boundaries
Contains all TypeScript/Preact source modules for the mobile receiver SPA, cleanly partitioned into pure protocol/sync logic (`protocol/`, `sync/`) and browser/audio/network adapters (`audio/`, `net/`, `ui/`).

## Inventory
- `main.tsx` — Preact application mount entry.
- `styles.css` — Dark-room-first mobile stylesheet (zero external fonts).
- `vite-env.d.ts` — Vite client/worker ambient TypeScript types.
- `protocol/` — Binary framing (`0x01`/`0x02`/`0x03`) & control JSON schemas.
- `sync/` — 4-timestamp SNTP clock sync, Min-RTT/Median filter, and 3-tier PI drift controller.
- `audio/` — WASM `opus-decoder` Web Worker wrapper, `AudioBufferSourceNode` look-ahead renderer, iOS background anchor.
- `net/` — Same-origin WebSocket client, `#` fragment auth parser, backoff & visibility recovery.
- `ui/` — Preact UI components (`App.tsx`).

## Invariants
- `protocol/` and `sync/` must stay pure (zero DOM, WebAudio, or WebSocket imports) so they run directly in Node Vitest unit tests.
- Strict TypeScript (`"strict": true`), zero `any`.

## Verification
- `npx tsc --noEmit && npm test`
