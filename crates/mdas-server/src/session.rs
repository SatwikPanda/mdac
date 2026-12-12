use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mdas_protocol::{
    error_codes, AudioStreamConfig, PublicSessionInfo, ServerControlMsg, StreamState,
};
use rand::RngCore;
use serde::Serialize;
use subtle::ConstantTimeEq;
use tokio::sync::broadcast;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct SessionConfig {
    pub pin: Option<String>,
    pub max_listeners: u16,
    pub audio_config: AudioStreamConfig,
    pub clock_epoch: Instant,
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            pin: None,
            max_listeners: 25,
            audio_config: AudioStreamConfig::default(),
            clock_epoch: Instant::now(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceiverSnapshot {
    pub device_id: u32,
    pub nickname: String,
    pub client_platform: String,
    pub ip: String,
    pub rtt_ms: f32,
    pub jitter_ms: f32,
    pub buffer_ms: f32,
    pub sync_error_ms: f32,
    pub manual_cal_ms: i16,
    pub reported_output_latency_ms: f32,
    pub dropped_late_frames: u32,
    pub dropped_tx_frames: u64,
    pub muted: bool,
    pub stale: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSnapshot {
    pub session_id: String,
    pub join_token: String,
    pub pin_enabled: bool,
    pub state: StreamState,
    pub listener_count: u16,
    pub max_listeners: u16,
    pub peak_level: f32,
    pub audio_config: AudioStreamConfig,
    pub receivers: Vec<ReceiverSnapshot>,
}

#[derive(Debug, Clone)]
pub enum ControlBroadcast {
    Status(ServerControlMsg),
    KickDevice(u32),
}

#[derive(Debug)]
struct ReceiverEntry {
    device_id: u32,
    reconnect_token: String,
    nickname: String,
    client_platform: String,
    ip: IpAddr,
    last_seen: Instant,
    rtt_ms: f32,
    jitter_ms: f32,
    buffer_ms: f32,
    sync_error_ms: f32,
    manual_cal_ms: i16,
    reported_output_latency_ms: f32,
    dropped_late_frames: u32,
    muted: bool,
}

#[derive(Debug)]
struct RateLimitState {
    failures: Vec<Instant>,
    blocked_until: Option<Instant>,
}

struct SessionInner {
    session_id: String,
    join_token: String,
    pin: Option<String>,
    state: StreamState,
    max_listeners: u16,
    audio_config: AudioStreamConfig,
    next_device_id: u32,
    receivers: HashMap<u32, ReceiverEntry>,
    auth_failures: HashMap<IpAddr, RateLimitState>,
}

#[derive(Clone)]
pub struct SessionManager {
    clock_epoch: Instant,
    peak_level_bits: Arc<AtomicU32>,
    inner: Arc<Mutex<SessionInner>>,
    control_tx: broadcast::Sender<ControlBroadcast>,
}

#[derive(Debug)]
pub struct AuthError {
    pub code: &'static str,
    pub message: String,
    pub fatal: bool,
}

impl SessionManager {
    pub fn new(cfg: SessionConfig) -> Self {
        let (control_tx, _) = broadcast::channel(64);
        let inner = SessionInner {
            session_id: Uuid::new_v4().to_string(),
            join_token: generate_token_hex(32),
            pin: cfg.pin.filter(|p| !p.trim().is_empty()),
            state: StreamState::Streaming,
            max_listeners: cfg.max_listeners,
            audio_config: cfg.audio_config,
            next_device_id: 1,
            receivers: HashMap::new(),
            auth_failures: HashMap::new(),
        };
        Self {
            clock_epoch: cfg.clock_epoch,
            peak_level_bits: Arc::new(AtomicU32::new(0.0f32.to_bits())),
            inner: Arc::new(Mutex::new(inner)),
            control_tx,
        }
    }

    pub fn set_peak_level(&self, peak: f32) {
        self.peak_level_bits
            .store(peak.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    pub fn peak_level(&self) -> f32 {
        f32::from_bits(self.peak_level_bits.load(Ordering::Relaxed))
    }

    pub fn host_now_us(&self) -> u64 {
        self.clock_epoch.elapsed().as_micros() as u64
    }

    pub fn is_streaming(&self) -> bool {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.state == StreamState::Streaming
    }

    pub fn subscribe_control(&self) -> broadcast::Receiver<ControlBroadcast> {
        self.control_tx.subscribe()
    }

    pub fn public_info(&self, requested_session_id: Option<&str>) -> Option<PublicSessionInfo> {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(sid) = requested_session_id {
            if !sid.is_empty() && sid != g.session_id {
                return None;
            }
        }
        Some(PublicSessionInfo {
            session_id: g.session_id.clone(),
            active: g.state != StreamState::Stopped,
            pin_required: g.pin.is_some(),
            state: g.state,
            listener_count: g.receivers.len() as u16,
            max_listeners: g.max_listeners,
            audio_config: g.audio_config.clone(),
        })
    }

    pub fn snapshot(&self, drop_lookup: &dyn Fn(u32) -> u64) -> SessionSnapshot {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let mut receivers: Vec<ReceiverSnapshot> = g
            .receivers
            .values()
            .map(|r| ReceiverSnapshot {
                device_id: r.device_id,
                nickname: r.nickname.clone(),
                client_platform: r.client_platform.clone(),
                ip: r.ip.to_string(),
                rtt_ms: r.rtt_ms,
                jitter_ms: r.jitter_ms,
                buffer_ms: r.buffer_ms,
                sync_error_ms: r.sync_error_ms,
                manual_cal_ms: r.manual_cal_ms,
                reported_output_latency_ms: r.reported_output_latency_ms,
                dropped_late_frames: r.dropped_late_frames,
                dropped_tx_frames: drop_lookup(r.device_id),
                muted: r.muted,
                stale: now.duration_since(r.last_seen) > Duration::from_secs(6),
            })
            .collect();
        receivers.sort_by_key(|r| r.device_id);

        SessionSnapshot {
            session_id: g.session_id.clone(),
            join_token: g.join_token.clone(),
            pin_enabled: g.pin.is_some(),
            state: g.state,
            listener_count: g.receivers.len() as u16,
            max_listeners: g.max_listeners,
            peak_level: self.peak_level(),
            audio_config: g.audio_config.clone(),
            receivers,
        }
    }

    pub fn pairing_url(&self, lan_ip: std::net::Ipv4Addr, port: u16) -> String {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        format!("http://{lan_ip}:{port}/#s={}&t={}", g.session_id, g.join_token)
    }

    pub fn set_stream_state(&self, next: StreamState) {
        let status_msg = {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.state = next;
            ServerControlMsg::SessionStatus {
                state: g.state,
                listener_count: g.receivers.len() as u16,
                audio_config: g.audio_config.clone(),
            }
        };
        let _ = self.control_tx.send(ControlBroadcast::Status(status_msg));
    }

    pub fn set_pin(&self, pin: Option<String>) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.pin = pin.and_then(|p| {
            let trimmed = p.trim().to_string();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            }
        });
    }

    pub fn regenerate_join_token(&self) -> String {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.join_token = generate_token_hex(32);
        g.join_token.clone()
    }

    pub fn authenticate_join(
        &self,
        ip: IpAddr,
        session_id: &str,
        join_token: Option<&str>,
        reconnect_token: Option<&str>,
        pin: Option<&str>,
        nickname: &str,
        client_platform: &str,
    ) -> Result<(u32, String, StreamState, AudioStreamConfig, u16), AuthError> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();

        if let Some(rl) = g.auth_failures.get(&ip) {
            if let Some(until) = rl.blocked_until {
                if now < until {
                    return Err(AuthError {
                        code: error_codes::RATE_LIMITED,
                        message: "Too many failed attempts. Wait 60 seconds.".into(),
                        fatal: true,
                    });
                }
            }
        }

        if g.state == StreamState::Stopped {
            return Err(AuthError {
                code: error_codes::SESSION_ENDED,
                message: "Session has ended.".into(),
                fatal: true,
            });
        }

        if session_id != g.session_id {
            Self::record_failure(&mut g.auth_failures, ip, now);
            return Err(AuthError {
                code: error_codes::AUTH_INVALID_TOKEN,
                message: "Invalid or expired session ID.".into(),
                fatal: true,
            });
        }

        // Check reconnect token first (matches an existing or previously-issued device)
        let reconnect_match = reconnect_token.and_then(|rt| {
            g.receivers
                .values()
                .find(|r| constant_time_eq(&r.reconnect_token, rt))
                .map(|r| r.device_id)
        });

        if reconnect_match.is_none() {
            let valid_token = join_token
                .map(|jt| constant_time_eq(&g.join_token, jt))
                .unwrap_or(false);

            if !valid_token {
                Self::record_failure(&mut g.auth_failures, ip, now);
                return Err(AuthError {
                    code: error_codes::AUTH_INVALID_TOKEN,
                    message: "Invalid or regenerated join token. Rescan QR code.".into(),
                    fatal: true,
                });
            }

            if let Some(expected_pin) = &g.pin {
                let provided = pin.unwrap_or("");
                if provided.is_empty() {
                    return Err(AuthError {
                        code: error_codes::AUTH_PIN_REQUIRED,
                        message: "Session PIN is required.".into(),
                        fatal: false,
                    });
                }
                if !constant_time_eq(expected_pin, provided) {
                    Self::record_failure(&mut g.auth_failures, ip, now);
                    return Err(AuthError {
                        code: error_codes::AUTH_PIN_INVALID,
                        message: "Incorrect session PIN.".into(),
                        fatal: false,
                    });
                }
            }

            if g.receivers.len() >= usize::from(g.max_listeners) {
                return Err(AuthError {
                    code: error_codes::SESSION_FULL,
                    message: "Maximum listener limit reached.".into(),
                    fatal: true,
                });
            }
        }

        g.auth_failures.remove(&ip);

        let device_id = if let Some(existing_id) = reconnect_match {
            existing_id
        } else {
            let id = g.next_device_id;
            g.next_device_id = g.next_device_id.wrapping_add(1).max(1);
            id
        };

        let new_reconnect = reconnect_token
            .filter(|_| reconnect_match.is_some())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| generate_token_hex(24));

        let clean_name: String = nickname.trim().chars().take(24).collect();
        let entry = ReceiverEntry {
            device_id,
            reconnect_token: new_reconnect.clone(),
            nickname: if clean_name.is_empty() {
                format!("Listener {device_id}")
            } else {
                clean_name
            },
            client_platform: client_platform.chars().take(64).collect(),
            ip,
            last_seen: now,
            rtt_ms: 0.0,
            jitter_ms: 0.0,
            buffer_ms: 0.0,
            sync_error_ms: 0.0,
            manual_cal_ms: 0,
            reported_output_latency_ms: 0.0,
            dropped_late_frames: 0,
            muted: false,
        };
        g.receivers.insert(device_id, entry);

        let count = g.receivers.len() as u16;
        let state = g.state;
        let cfg = g.audio_config.clone();

        let status = ServerControlMsg::SessionStatus {
            state,
            listener_count: count,
            audio_config: cfg.clone(),
        };
        let _ = self.control_tx.send(ControlBroadcast::Status(status));

        Ok((device_id, new_reconnect, state, cfg, count))
    }

    pub fn update_metrics(
        &self,
        device_id: u32,
        rtt_ms: f32,
        jitter_ms: f32,
        buffer_ms: f32,
        sync_error_ms: f32,
        manual_cal_ms: i16,
        reported_output_latency_ms: f32,
        dropped_late_frames: u32,
        muted: bool,
    ) {
        let broadcast_status = {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(r) = g.receivers.get_mut(&device_id) {
                r.last_seen = Instant::now();
                r.rtt_ms = rtt_ms;
                r.jitter_ms = jitter_ms;
                r.buffer_ms = buffer_ms;
                r.sync_error_ms = sync_error_ms;
                r.manual_cal_ms = manual_cal_ms;
                r.reported_output_latency_ms = reported_output_latency_ms;
                r.dropped_late_frames = dropped_late_frames;
                r.muted = muted;
            }
            Self::recompute_group_delay_locked(&mut g)
        };
        if let Some(status) = broadcast_status {
            let _ = self.control_tx.send(ControlBroadcast::Status(status));
        }
    }

    pub fn touch_device(&self, device_id: u32) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(r) = g.receivers.get_mut(&device_id) {
            r.last_seen = Instant::now();
        }
    }

    pub fn remove_device(&self, device_id: u32) {
        let status = {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if g.receivers.remove(&device_id).is_none() {
                return;
            }
            let _ = Self::recompute_group_delay_locked(&mut g);
            ServerControlMsg::SessionStatus {
                state: g.state,
                listener_count: g.receivers.len() as u16,
                audio_config: g.audio_config.clone(),
            }
        };
        let _ = self.control_tx.send(ControlBroadcast::Status(status));
    }

    pub fn kick_device(&self, device_id: u32) -> bool {
        let existed = {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.receivers.remove(&device_id).is_some()
        };
        if existed {
            let _ = self.control_tx.send(ControlBroadcast::KickDevice(device_id));
            let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let _ = self.control_tx.send(ControlBroadcast::Status(
                ServerControlMsg::SessionStatus {
                    state: g.state,
                    listener_count: g.receivers.len() as u16,
                    audio_config: g.audio_config.clone(),
                },
            ));
        }
        existed
    }

    fn recompute_group_delay_locked(g: &mut SessionInner) -> Option<ServerControlMsg> {
        let pairs: Vec<(f32, f32)> = g
            .receivers
            .values()
            .map(|r| (r.reported_output_latency_ms, r.jitter_ms))
            .collect();
        let next_ms = compute_auto_group_delay_ms(&pairs);
        let prev_ms = g.audio_config.recommended_group_delay_ms;
        if next_ms.abs_diff(prev_ms) >= 15 {
            g.audio_config.recommended_group_delay_ms = next_ms;
            Some(ServerControlMsg::SessionStatus {
                state: g.state,
                listener_count: g.receivers.len() as u16,
                audio_config: g.audio_config.clone(),
            })
        } else {
            None
        }
    }

    fn record_failure(map: &mut HashMap<IpAddr, RateLimitState>, ip: IpAddr, now: Instant) {
        let state = map.entry(ip).or_insert_with(|| RateLimitState {
            failures: Vec::new(),
            blocked_until: None,
        });
        state
            .failures
            .retain(|t| now.duration_since(*t) <= Duration::from_secs(30));
        state.failures.push(now);
        if state.failures.len() >= 5 {
            state.blocked_until = Some(now + Duration::from_secs(60));
        }
    }
}

pub fn compute_auto_group_delay_ms(receivers: &[(f32, f32)]) -> u16 {
    if receivers.is_empty() {
        return 200;
    }
    let mut max_out = 0.0f32;
    let mut max_jit = 0.0f32;
    for &(out_ms, jit_ms) in receivers {
        if out_ms.is_finite() {
            max_out = max_out.max(out_ms.clamp(0.0, 350.0));
        }
        if jit_ms.is_finite() {
            max_jit = max_jit.max(jit_ms.clamp(0.0, 80.0));
        }
    }
    let jit_margin = (max_jit * 2.0).max(40.0);
    (max_out + jit_margin + 80.0).round().clamp(140.0, 480.0) as u16
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}

fn generate_token_hex(num_bytes: usize) -> String {
    let mut bytes = vec![0u8; num_bytes];
    rand::thread_rng().fill_bytes(&mut bytes);
    let mut out = String::with_capacity(num_bytes * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(out, "{b:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn enforces_token_pin_and_rate_limit() {
        let mgr = SessionManager::new(SessionConfig {
            pin: Some("4821".into()),
            max_listeners: 5,
            ..Default::default()
        });
        let ip = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 55));
        let snap = mgr.snapshot(&|_| 0);

        // Wrong token fails 5 times -> rate-limited
        for _ in 0..5 {
            let err = mgr
                .authenticate_join(ip, &snap.session_id, Some("bad"), None, Some("4821"), "P", "iOS")
                .expect_err("must reject");
            assert_eq!(err.code, error_codes::AUTH_INVALID_TOKEN);
        }
        let limited = mgr
            .authenticate_join(
                ip,
                &snap.session_id,
                Some(&snap.join_token),
                None,
                Some("4821"),
                "P",
                "iOS",
            )
            .expect_err("must rate limit");
        assert_eq!(limited.code, error_codes::RATE_LIMITED);

        // Valid IP2 succeeds
        let ip2 = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 56));
        let ok = mgr
            .authenticate_join(
                ip2,
                &snap.session_id,
                Some(&snap.join_token),
                None,
                Some("4821"),
                "Alex",
                "Android",
            )
            .expect("valid join");
        assert_eq!(ok.0, 1);
    }

    #[test]
    fn computes_auto_group_delay_for_wired_and_bluetooth_mix() {
        assert_eq!(compute_auto_group_delay_ms(&[]), 200);
        // Wired-only (15ms output latency, 5ms jitter -> 15 + 40 + 80 = 135 -> clamped 140)
        assert_eq!(compute_auto_group_delay_ms(&[(15.0, 5.0)]), 140);
        // Mixed wired (15ms) + Bluetooth (240ms, 10ms jitter -> 240 + 40 + 80 = 360)
        assert_eq!(
            compute_auto_group_delay_ms(&[(15.0, 5.0), (240.0, 10.0)]),
            360
        );
    }
}
