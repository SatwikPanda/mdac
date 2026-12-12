use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamState {
    Stopped,
    Streaming,
    Paused,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioStreamConfig {
    pub sample_rate_hz: u32,
    pub channels: u8,
    pub frame_duration_ms: u16,
    pub bitrate_bps: u32,
    pub recommended_group_delay_ms: u16,
}

impl Default for AudioStreamConfig {
    fn default() -> Self {
        Self {
            sample_rate_hz: 48_000,
            channels: 2,
            frame_duration_ms: 20,
            bitrate_bps: 128_000,
            recommended_group_delay_ms: 150,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ClientControlMsg {
    Join {
        protocol_version: u8,
        session_id: String,
        join_token: Option<String>,
        reconnect_token: Option<String>,
        pin: Option<String>,
        nickname: String,
        client_platform: String,
    },
    ClientMetrics {
        rtt_ms: f32,
        jitter_ms: f32,
        buffer_ms: f32,
        sync_error_ms: f32,
        manual_cal_ms: i16,
        reported_output_latency_ms: f32,
        dropped_late_frames: u32,
        muted: bool,
    },
    Leave,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ServerControlMsg {
    JoinAck {
        device_id: u32,
        reconnect_token: String,
        session_state: StreamState,
        audio_config: AudioStreamConfig,
        listener_count: u16,
    },
    SessionStatus {
        state: StreamState,
        listener_count: u16,
        audio_config: AudioStreamConfig,
    },
    SyncPulse {
        pulse_id: u32,
        target_host_ts_us: u64,
    },
    Error {
        code: String,
        message: String,
        fatal: bool,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublicSessionInfo {
    pub session_id: String,
    pub active: bool,
    pub pin_required: bool,
    pub state: StreamState,
    pub listener_count: u16,
    pub max_listeners: u16,
    pub audio_config: AudioStreamConfig,
}
