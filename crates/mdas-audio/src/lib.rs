pub mod encoder;
pub mod mixer;
pub mod pipeline;
pub mod synthetic;
pub mod traits;
#[cfg(windows)]
pub mod wasapi_win;

pub use encoder::RustyOpusEncoder;
pub use pipeline::{start_audio_pipeline, AudioPipelineHandle};
pub use synthetic::SyntheticSineCapture;
pub use traits::{
    AudioCaptureSource, AudioEncoder, AudioError, AudioProfile, EncodedAudioFrame, PcmChunk,
};
#[cfg(windows)]
pub use wasapi_win::{list_render_devices, WasapiLoopbackCapture};

#[cfg(not(windows))]
pub fn list_render_devices() -> Vec<String> {
    Vec::new()
}
