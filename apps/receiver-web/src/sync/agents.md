# `apps/receiver-web/src/sync/` — Synchronization Math & Drift Control

## Purpose & Boundaries
Pure algorithmic core for clock synchronization (`timeSync.ts`) and playback rate drift control (`driftController.ts`). Contains zero DOM, WebSocket, or Web Audio API references.

## Inventory
- `timeSync.ts` — 4-timestamp SNTP offset calculator with N=21 circular buffer, lowest-25% RTT quartile median filter, bounded post-burst EWMA slew, and jitter estimator.
- `timeSync.test.ts` — Unit tests verifying convergence and asymmetric Wi-Fi spike rejection.
- `driftController.ts` — 3-tier playback rate controller (±8 ms deadband, PI soft-lock, 200 ms hard resync threshold, 120 ms floor, and micro-fade helper).
- `driftController.test.ts` — Unit tests verifying clamping, convergence, and resync triggers.

## Invariants
- Keep `playbackRate` bounded to `±0.5%` (`[0.995, 1.005]`) within `±45 ms` and `±1.5%` (`[0.985, 1.015]`) for smooth catch-up below the `200 ms` hard-resync threshold.
- Keep all calculations deterministic and unit-tested.

## Verification
- `npx vitest run src/sync/`
