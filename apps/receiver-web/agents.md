# `apps/receiver-web/` — Mobile Browser Audio Receiver SPA

## Purpose & Boundaries
Zero-install, zero-CDN mobile browser receiver targeting iOS Safari and Android Chrome over plain `http://<LAN-IP>:<PORT>` (with progressive enhancements when `window.isSecureContext === true`). Compiled into `dist/` and embedded into `crates/mdas-server` via `rust-embed`.

## Inventory
- `package.json` — Dependencies (`preact`, `opus-decoder`, `vite`, `vitest`, `typescript`).
- `tsconfig.json` — Strict TypeScript config (`strict: true`, `noImplicitAny: true`).
- `vite.config.ts` — Vite + Preact build config producing offline static bundle in `dist/`.
- `vitest.config.ts` — Unit test runner config for pure `protocol/` and `sync/` modules.
- `index.html` — Dark-room mobile HTML shell with zero external requests.
- `public/` — Static media assets (`silent.wav`).
- `src/` — Receiver TypeScript source modules and Preact UI.

## Invariants
- Never load external CDNs, fonts, analytics, or internet URLs.
- Never require `[SecureContext]`-only APIs (`AudioWorklet`, `WebCodecs`, `RTCPeerConnection`, `navigator.audioSession`, `WakeLock`) without working plain-HTTP fallbacks.
- Build `dist/` before compiling `crates/mdas-server` or `apps/desktop-host`.

## Verification
- `npx tsc --noEmit`
- `npm test`
- `npm run build`
