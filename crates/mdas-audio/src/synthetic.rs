use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::traits::{AudioCaptureSource, AudioError, PcmChunk};

/// Deterministic 440 Hz stereo sine wave generator for automated tests and offline demos.
pub struct SyntheticSineCapture {
    pub freq_hz: f32,
    pub amplitude: f32,
}

impl Default for SyntheticSineCapture {
    fn default() -> Self {
        Self {
            freq_hz: 440.0,
            amplitude: 0.18,
        }
    }
}

impl AudioCaptureSource for SyntheticSineCapture {
    fn run(
        self: Box<Self>,
        mut producer: rtrb::Producer<PcmChunk>,
        stop_flag: Arc<AtomicBool>,
    ) -> Result<(), AudioError> {
        let sample_rate = 48_000u32;
        let chunk_frames = 480usize; // 10ms cadence
        let chunk_dur = Duration::from_millis(10);
        let mut next_tick = Instant::now();
        let mut phase_idx: u64 = 0;

        while !stop_flag.load(Ordering::Relaxed) {
            let mut samples = Vec::with_capacity(chunk_frames * 2);
            for _ in 0..chunk_frames {
                let t = (phase_idx as f32) / (sample_rate as f32);
                let val = (2.0 * std::f32::consts::PI * self.freq_hz * t).sin() * self.amplitude;
                samples.push(val);
                samples.push(val);
                phase_idx += 1;
            }

            let chunk = PcmChunk {
                samples,
                sample_rate_hz: sample_rate,
                channels: 2,
                discontinuity: false,
                is_silence: false,
            };

            let _ = producer.push(chunk);

            next_tick += chunk_dur;
            let now = Instant::now();
            if next_tick > now {
                std::thread::sleep(next_tick - now);
            } else {
                next_tick = now;
            }
        }

        Ok(())
    }
}
