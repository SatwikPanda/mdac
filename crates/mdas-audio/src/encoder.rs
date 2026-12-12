use rusty_opus::{Application, OpusEncoder};

use crate::traits::{AudioEncoder, AudioError, AudioProfile};

pub struct RustyOpusEncoder {
    encoder: OpusEncoder,
    frame_samples: usize,
}

impl RustyOpusEncoder {
    pub fn new(profile: AudioProfile) -> Result<Self, AudioError> {
        let app = match profile {
            AudioProfile::LowLatency => Application::RestrictedLowDelay,
            AudioProfile::BalancedMovie | AudioProfile::BandwidthSaver => Application::Audio,
        };

        let mut encoder = OpusEncoder::new(48_000, 2, app)
            .map_err(|e| AudioError::Encoder(format!("init failed: {e:?}")))?;
        encoder.bitrate_bps = profile.bitrate_bps() as i32;

        Ok(Self {
            encoder,
            frame_samples: profile.frame_samples_per_channel(),
        })
    }
}

impl AudioEncoder for RustyOpusEncoder {
    fn frame_samples_per_channel(&self) -> usize {
        self.frame_samples
    }

    fn encode_stereo_f32(
        &mut self,
        interleaved_stereo: &[f32],
        out: &mut [u8],
    ) -> Result<usize, AudioError> {
        let expected_len = self.frame_samples * 2;
        if interleaved_stereo.len() != expected_len {
            return Err(AudioError::Encoder(format!(
                "expected {expected_len} interleaved f32 samples, got {}",
                interleaved_stereo.len()
            )));
        }
        self.encoder
            .encode(interleaved_stereo, self.frame_samples, out)
            .map_err(|e| AudioError::Encoder(format!("encode failed: {e:?}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_20ms_stereo_sine_frame() {
        let mut enc = RustyOpusEncoder::new(AudioProfile::BalancedMovie).expect("encoder");
        let samples = enc.frame_samples_per_channel();
        assert_eq!(samples, 960);

        let mut pcm = Vec::with_capacity(samples * 2);
        for i in 0..samples {
            let s = (2.0 * std::f32::consts::PI * 440.0 * (i as f32) / 48_000.0).sin() * 0.25;
            pcm.push(s);
            pcm.push(s);
        }

        let mut out = [0u8; 1500];
        let n = enc.encode_stereo_f32(&pcm, &mut out).expect("encode");
        assert!(n > 10 && n < 1500);
    }
}
