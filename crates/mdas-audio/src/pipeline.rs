use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use bytes::BytesMut;
use mdas_protocol::{
    encode_audio_frame, AudioHeader, AUDIO_FLAG_SILENCE_DTX, AUDIO_FLAG_STREAM_DISCONTINUITY,
    MAX_OPUS_PAYLOAD_LEN,
};
use tokio::sync::mpsc;

use crate::mixer::{compute_peak_abs, mix_to_stereo_f32, resample_stereo_linear};
use crate::traits::{AudioCaptureSource, AudioEncoder, AudioProfile, EncodedAudioFrame, PcmChunk};

pub struct AudioPipelineHandle {
    stop_flag: Arc<AtomicBool>,
    capture_thread: Option<JoinHandle<()>>,
    encoder_thread: Option<JoinHandle<()>>,
}

impl AudioPipelineHandle {
    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(h) = self.capture_thread.take() {
            let _ = h.join();
        }
        if let Some(h) = self.encoder_thread.take() {
            let _ = h.join();
        }
    }
}

impl Drop for AudioPipelineHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn start_audio_pipeline(
    capture: Box<dyn AudioCaptureSource>,
    mut encoder: Box<dyn AudioEncoder>,
    profile: AudioProfile,
    clock_epoch: Instant,
    test_tone_frames: Arc<AtomicU32>,
    out_tx: mpsc::Sender<EncodedAudioFrame>,
) -> AudioPipelineHandle {
    let stop_flag = Arc::new(AtomicBool::new(false));
    let (producer, mut consumer) = rtrb::RingBuffer::<PcmChunk>::new(128);

    let cap_stop = Arc::clone(&stop_flag);
    let capture_thread = thread::Builder::new()
        .name("mdas-audio-capture".into())
        .spawn(move || {
            if let Err(e) = capture.run(producer, cap_stop) {
                tracing::error!("Audio capture thread exited with error: {e}");
            }
        })
        .ok();

    let enc_stop = Arc::clone(&stop_flag);
    let encoder_thread = thread::Builder::new()
        .name("mdas-audio-encoder".into())
        .spawn(move || {
            let frame_samples = encoder.frame_samples_per_channel();
            let needed_interleaved = frame_samples * 2;
            let mut stereo_scratch = Vec::with_capacity(4096);
            let mut resampled_scratch = Vec::with_capacity(4096);
            let mut accumulator: Vec<f32> = Vec::with_capacity(needed_interleaved * 2);
            let mut opus_out = [0u8; MAX_OPUS_PAYLOAD_LEN];
            let mut pkt_buf = BytesMut::with_capacity(MAX_OPUS_PAYLOAD_LEN + 32);

            let mut seq: u32 = 0;
            let mut base_epoch_us: Option<u64> = None;
            let mut samples_since_base: u64 = 0;
            let mut pending_discontinuity = false;
            let mut test_tone_phase: u64 = 0;
            let mut test_tone_buf: Vec<f32> = Vec::with_capacity(needed_interleaved);

            while !enc_stop.load(Ordering::Relaxed) {
                let Ok(chunk) = consumer.pop() else {
                    thread::sleep(Duration::from_millis(2));
                    continue;
                };

                if chunk.discontinuity {
                    pending_discontinuity = true;
                    accumulator.clear();
                    base_epoch_us = None;
                    samples_since_base = 0;
                }

                mix_to_stereo_f32(&chunk.samples, chunk.channels, &mut stereo_scratch);
                resample_stereo_linear(
                    &stereo_scratch,
                    chunk.sample_rate_hz,
                    48_000,
                    &mut resampled_scratch,
                );
                accumulator.extend_from_slice(&resampled_scratch);

                while accumulator.len() >= needed_interleaved {
                    let remaining_tone = test_tone_frames.load(Ordering::Relaxed);
                    let frame_slice: &[f32] = if remaining_tone > 0 {
                        test_tone_frames.store(remaining_tone.saturating_sub(1), Ordering::Relaxed);
                        test_tone_buf.clear();
                        for _ in 0..frame_samples {
                            let t = (test_tone_phase as f32) / 48_000.0;
                            let chime = ((2.0 * std::f32::consts::PI * 440.0 * t).sin()
                                + (2.0 * std::f32::consts::PI * 554.37 * t).sin())
                                * 0.22;
                            test_tone_buf.push(chime);
                            test_tone_buf.push(chime);
                            test_tone_phase = test_tone_phase.wrapping_add(1);
                        }
                        &test_tone_buf
                    } else {
                        test_tone_phase = 0;
                        &accumulator[..needed_interleaved]
                    };
                    let peak_level = compute_peak_abs(frame_slice);
                    let is_silence = (remaining_tone == 0 && chunk.is_silence) || peak_level < 1e-5;

                    match encoder.encode_stereo_f32(frame_slice, &mut opus_out) {
                        Ok(opus_len) => {
                            let now_us = clock_epoch.elapsed().as_micros() as u64;
                            let base_us = *base_epoch_us.get_or_insert(now_us);
                            let mut host_ts_us = base_us
                                .saturating_add(samples_since_base.saturating_mul(1_000_000) / 48_000);
                            let diff_signed: i128 = (now_us as i128) - (host_ts_us as i128);
                            if diff_signed.abs() > 500_000 {
                                base_epoch_us = Some(now_us);
                                samples_since_base = 0;
                                host_ts_us = now_us;
                            } else if diff_signed.abs() > 15_000 {
                                let nudge = diff_signed.clamp(-200, 200);
                                let nudged_base = ((base_us as i128) + nudge).max(0) as u64;
                                base_epoch_us = Some(nudged_base);
                                host_ts_us = nudged_base.saturating_add(
                                    samples_since_base.saturating_mul(1_000_000) / 48_000,
                                );
                            }
                            let mut flags = 0u8;
                            if is_silence {
                                flags |= AUDIO_FLAG_SILENCE_DTX;
                            }
                            if pending_discontinuity {
                                flags |= AUDIO_FLAG_STREAM_DISCONTINUITY;
                                pending_discontinuity = false;
                            }

                            let header = AudioHeader {
                                flags,
                                profile_id: profile.profile_id(),
                                seq,
                                host_ts_us,
                            };

                            if let Ok(packet) =
                                encode_audio_frame(&mut pkt_buf, &header, &opus_out[..opus_len])
                            {
                                let _ = out_tx.try_send(EncodedAudioFrame {
                                    packet,
                                    seq,
                                    host_ts_us,
                                    peak_level,
                                });
                            }

                            seq = seq.wrapping_add(1);
                            samples_since_base =
                                samples_since_base.saturating_add(frame_samples as u64);
                        }
                        Err(e) => {
                            tracing::error!("Opus encode failed: {e}");
                        }
                    }

                    accumulator.drain(..needed_interleaved);
                }
            }
        })
        .ok();

    AudioPipelineHandle {
        stop_flag,
        capture_thread,
        encoder_thread,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encoder::RustyOpusEncoder;
    use crate::synthetic::SyntheticSineCapture;
    use mdas_protocol::{decode_binary_frame, BinaryFrameRef};

    #[tokio::test]
    async fn synthetic_pipeline_emits_valid_opus_packets() {
        let (tx, mut rx) = mpsc::channel(32);
        let profile = AudioProfile::BalancedMovie;
        let enc = RustyOpusEncoder::new(profile).expect("encoder");
        let mut handle = start_audio_pipeline(
            Box::new(SyntheticSineCapture::default()),
            Box::new(enc),
            profile,
            Instant::now(),
            Arc::new(AtomicU32::new(0)),
            tx,
        );

        let f1 = tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .expect("timeout")
            .expect("frame1");
        let f2 = tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .expect("timeout")
            .expect("frame2");

        assert_eq!(f1.seq, 0);
        assert_eq!(f2.seq, 1);
        assert_eq!(f2.host_ts_us - f1.host_ts_us, 20_000);
        assert!(matches!(
            decode_binary_frame(&f1.packet),
            Ok(BinaryFrameRef::Audio { .. })
        ));

        handle.stop();
    }
}
