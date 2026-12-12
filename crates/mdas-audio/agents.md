# `crates/mdas-audio/` — Real-Time Audio Capture, Mixing, & Opus Encoding

## Purpose & Boundaries
Owns OS system audio loopback capture (`wasapi_win.rs` on Windows, `synthetic.rs` for testing), lock-free `rtrb` ring buffering, channel downmix/resampling to 48 kHz stereo `f32`, and single-pass RFC 6716 Opus encoding (`rusty-opus`).

## Inventory
- `Cargo.toml` — Crate manifest (`wasapi` on Windows, `rtrb`, `rusty-opus`, `bytes`, `tokio`, `thiserror`, `mdas-protocol`).
- `src/` — Audio trait seams, DSP mixer, encoder, capture adapters, and pipeline runner.

## Invariants
- Never allocate, lock mutexes, or await I/O on the OS audio capture thread.
- Always bridge capture -> encoder via lock-free `rtrb`.
- Handle WASAPI silence stalls and `AUDCLNT_E_DEVICE_INVALIDATED` gracefully without breaking the monotonic sample clock.

## Verification
- `cargo test -p mdas-audio`
