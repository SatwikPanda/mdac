# `apps/receiver-web/public/` — Static Public Assets

## Purpose & Boundaries
Static assets copied verbatim into `dist/` without bundler transformation.

## Inventory
- `silent.wav` — Minimal 0.5-second 8 kHz 16-bit mono PCM silent WAV file (`< 9 KB`) used to anchor iOS Safari media playback.

## Invariants
- Keep total asset size minimal and 100% self-contained.
