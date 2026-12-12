# `apps/receiver-web/src/sync/` — Synchronization Math & Drift Control

## Purpose & Boundaries
Pure algorithmic core for clock synchronization (`timeSync.ts`) and playback rate drift control (`driftController.ts`). Contains zero DOM, WebSocket, or Web Audio API references.

## Inventory
- `timeSync.ts` — 4-timestamp SNTP offset calculator with N=21 circular buffer, lowest-25% RTT quartile median filter, and jitter estimator.
- `timeSync.test.ts` — Unit tests verifying convergence and asymmetric Wi-Fi spike rejection.
- `driftController.ts` — 3-tier playback rate controller (deadband, PI soft-lock, hard resync + 5ms crossfade).
- `driftController.test.ts` — Unit tests verifying clamping, convergence, and resync triggers.

## Invariants
- Never exceed `±0.5%` (`[0.995, 1.005]`) `playbackRate` adjustment during soft-lock.
- Keep all calculations deterministic and unit-tested.

## Verification
- `npx vitest run src/sync/`
