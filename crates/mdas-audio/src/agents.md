# `crates/mdas-audio/src/` — Audio Engine Source

## Purpose & Boundaries
Implements the `AudioCaptureSource` and `AudioEncoder` seams, pure PCM format normalization, WASAPI loopback capture, synthetic test capture, and the lock-free `rtrb` pipeline.

## Inventory
- `lib.rs` — Crate exports.
- `traits.rs` — `AudioCaptureSource`, `AudioEncoder`, `AudioProfile`, `PcmChunk`, `EncodedAudioFrame`, `AudioError`.
- `mixer.rs` — Pure channel downmix/upmix and linear resampler to 48 kHz stereo `f32` + unit tests.
- `encoder.rs` — `RustyOpusEncoder` implementing `AudioEncoder` + round-trip RMS/frame unit tests.
- `synthetic.rs` — `SyntheticSineCapture` emitting 440 Hz stereo sine chunks for hardware-free testing.
- `wasapi_win.rs` — `#[cfg(windows)]` WASAPI shared-mode loopback capture with silence watchdog and device-invalidation recovery.
- `pipeline.rs` — Spawns capture + encoder threads bridged by `rtrb` and outputs `EncodedAudioFrame`s to Tokio.

## Verification
- `cargo test -p mdas-audio`
