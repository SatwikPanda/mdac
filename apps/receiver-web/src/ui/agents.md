# `apps/receiver-web/src/ui/` — Mobile Receiver UI Components

## Purpose & Boundaries
Dark-room-friendly Preact UI layer for session joining, playback control, volume/mute, per-device Bluetooth sync calibration, and collapsible diagnostics.

## Inventory
- `App.tsx` — Root Preact UI coordinating PreJoin, Syncing, Playing, Recovering, and Terminal error states.

## Invariants
- Keep heavy DSP/sync/network state outside Preact render cycles; update UI diagnostics at low cadence (`~2 Hz`).
- Provide explicit `±250 ms` Bluetooth sync calibration slider + quick presets.

## Verification
- `npx tsc --noEmit && npm run build`
