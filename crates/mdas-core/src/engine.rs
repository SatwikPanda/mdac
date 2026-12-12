use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use mdas_audio::{
    list_render_devices, start_audio_pipeline, AudioCaptureSource, AudioError,
    AudioPipelineHandle, AudioProfile, EncodedAudioFrame, RustyOpusEncoder, SyntheticSineCapture,
};
#[cfg(windows)]
use mdas_audio::WasapiLoopbackCapture;
use mdas_net::{discover_lan_interfaces, render_pairing_qr_unicode, LanInterface, NetError};
use mdas_server::{
    AudioDeviceControl, MdasServer, ServerConfig, ServerError, ServerHandle, SessionConfig,
};
use thiserror::Error;
use tokio::sync::mpsc;

#[derive(Debug, Error)]
pub enum EngineError {
    #[error("network discovery error: {0}")]
    Net(#[from] NetError),
    #[error("audio pipeline error: {0}")]
    Audio(#[from] AudioError),
    #[error("server error: {0}")]
    Server(#[from] ServerError),
}

#[derive(Debug, Clone)]
pub struct EngineConfig {
    pub port: u16,
    pub pin: Option<String>,
    pub max_listeners: u16,
    pub profile: AudioProfile,
    pub synthetic_audio: bool,
    pub device_filter: Option<String>,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            port: 8765,
            pin: None,
            max_listeners: 25,
            profile: AudioProfile::BalancedMovie,
            synthetic_audio: false,
            device_filter: None,
        }
    }
}

pub struct MdasEngine {
    server: ServerHandle,
    audio_pipeline: AudioPipelineHandle,
    bridge_task: tokio::task::JoinHandle<()>,
    pub interfaces: Vec<LanInterface>,
    pub advertised_ip: Ipv4Addr,
}

impl MdasEngine {
    pub async fn start(cfg: EngineConfig) -> Result<Self, EngineError> {
        let clock_epoch = Instant::now();
        let interfaces = discover_lan_interfaces().unwrap_or_default();
        let advertised_ip = interfaces
            .first()
            .map(|i| i.ipv4)
            .unwrap_or(Ipv4Addr::LOCALHOST);

        let available_devices = if cfg.synthetic_audio {
            vec!["Synthetic 440 Hz Test Tone".into()]
        } else {
            list_render_devices()
        };
        let test_tone_frames = Arc::new(AtomicU32::new(0));
        let audio_device_ctrl = AudioDeviceControl {
            selected_device: Arc::new(Mutex::new(cfg.device_filter.clone())),
            active_device: Arc::new(Mutex::new("Default Output".into())),
            reopen_flag: Arc::new(AtomicBool::new(false)),
            available_devices: Arc::new(Mutex::new(available_devices)),
            test_tone_frames: Arc::clone(&test_tone_frames),
        };

        let server = MdasServer::spawn(ServerConfig {
            bind_ip: Ipv4Addr::UNSPECIFIED,
            port: cfg.port,
            advertised_lan_ip: advertised_ip,
            session: SessionConfig {
                pin: cfg.pin,
                max_listeners: cfg.max_listeners,
                audio_config: cfg.profile.to_stream_config(),
                clock_epoch,
            },
            audio_device: audio_device_ctrl.clone(),
        })
        .await?;

        let (audio_tx, mut audio_rx) = mpsc::channel::<EncodedAudioFrame>(64);
        let encoder = RustyOpusEncoder::new(cfg.profile)?;
        let capture: Box<dyn AudioCaptureSource> = if cfg.synthetic_audio {
            Box::new(SyntheticSineCapture::default())
        } else {
            #[cfg(windows)]
            {
                Box::new(WasapiLoopbackCapture {
                    selected_device: Arc::clone(&audio_device_ctrl.selected_device),
                    reopen_flag: Arc::clone(&audio_device_ctrl.reopen_flag),
                    active_device_out: Arc::clone(&audio_device_ctrl.active_device),
                })
            }
            #[cfg(not(windows))]
            {
                Box::new(SyntheticSineCapture::default())
            }
        };

        let audio_pipeline = start_audio_pipeline(
            capture,
            Box::new(encoder),
            cfg.profile,
            clock_epoch,
            test_tone_frames,
            audio_tx,
        );

        let fanout = server.fanout.clone();
        let session = server.session.clone();
        let bridge_task = tokio::spawn(async move {
            while let Some(frame) = audio_rx.recv().await {
                if session.is_streaming() {
                    session.set_peak_level(frame.peak_level);
                    fanout.broadcast(&frame.packet);
                } else {
                    session.set_peak_level(0.0);
                }
            }
        });

        Ok(Self {
            server,
            audio_pipeline,
            bridge_task,
            interfaces,
            advertised_ip,
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.server.local_addr
    }

    pub fn pairing_url(&self) -> String {
        self.server
            .session
            .pairing_url(self.advertised_ip, self.server.local_addr.port())
    }

    pub fn host_dashboard_url(&self) -> String {
        format!("http://127.0.0.1:{}/host", self.server.local_addr.port())
    }

    pub fn terminal_qr(&self) -> Result<String, EngineError> {
        Ok(render_pairing_qr_unicode(&self.pairing_url())?)
    }

    pub async fn shutdown(mut self) {
        self.audio_pipeline.stop();
        self.bridge_task.abort();
        self.server.shutdown().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn engine_starts_and_shuts_down_cleanly_in_synthetic_mode() {
        let engine = MdasEngine::start(EngineConfig {
            port: 0,
            synthetic_audio: true,
            ..Default::default()
        })
        .await
        .expect("engine start");

        assert!(engine.pairing_url().starts_with("http://"));
        assert!(engine.host_dashboard_url().contains("/host"));
        assert!(!engine.terminal_qr().expect("qr").is_empty());

        engine.shutdown().await;
    }
}
