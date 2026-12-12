use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use bytes::Bytes;
use mdas_protocol::AudioStreamConfig;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AudioError {
    #[error("audio capture initialization failed: {0}")]
    CaptureInit(String),
    #[error("audio device invalidated")]
    DeviceInvalidated,
    #[error("opus encoder error: {0}")]
    Encoder(String),
    #[error("protocol error: {0}")]
    Protocol(#[from] mdas_protocol::ProtocolError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioProfile {
    BalancedMovie,
    LowLatency,
    BandwidthSaver,
}

impl AudioProfile {
    pub fn profile_id(self) -> u8 {
        match self {
            Self::BalancedMovie => 0,
            Self::LowLatency => 1,
            Self::BandwidthSaver => 2,
        }
    }

    pub fn bitrate_bps(self) -> u32 {
        match self {
            Self::BalancedMovie => 128_000,
            Self::LowLatency => 160_000,
            Self::BandwidthSaver => 64_000,
        }
    }

    pub fn frame_duration_ms(self) -> u16 {
        match self {
            Self::BalancedMovie | Self::BandwidthSaver => 20,
            Self::LowLatency => 10,
        }
    }

    pub fn frame_samples_per_channel(self) -> usize {
        (48_000 * usize::from(self.frame_duration_ms())) / 1000
    }

    pub fn to_stream_config(self) -> AudioStreamConfig {
        AudioStreamConfig {
            sample_rate_hz: 48_000,
            channels: 2,
            frame_duration_ms: self.frame_duration_ms(),
            bitrate_bps: self.bitrate_bps(),
            recommended_group_delay_ms: 150,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PcmChunk {
    pub samples: Vec<f32>,
    pub sample_rate_hz: u32,
    pub channels: u16,
    pub discontinuity: bool,
    pub is_silence: bool,
}

#[derive(Debug, Clone)]
pub struct EncodedAudioFrame {
    pub packet: Bytes,
    pub seq: u32,
    pub host_ts_us: u64,
    pub peak_level: f32,
}

pub trait AudioCaptureSource: Send + 'static {
    fn run(
        self: Box<Self>,
        producer: rtrb::Producer<PcmChunk>,
        stop_flag: Arc<AtomicBool>,
    ) -> Result<(), AudioError>;
}

pub trait AudioEncoder: Send + 'static {
    fn frame_samples_per_channel(&self) -> usize;
    fn encode_stereo_f32(
        &mut self,
        interleaved_stereo: &[f32],
        out: &mut [u8],
    ) -> Result<usize, AudioError>;
}
