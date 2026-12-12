use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::IntoResponse,
    routing::{get, post},
    serve::ListenerExt,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::net::TcpListener;

use crate::assets::serve_static;
use crate::fanout::AudioFanout;
use crate::host_api::{
    host_dashboard_page, host_get_state, host_kick_device, host_regen_qr, host_select_audio_device,
    host_select_nic, host_set_pin, host_set_state, host_test_tone,
};
use crate::session::{SessionConfig, SessionManager};
use crate::ws::ws_handler;

#[derive(Debug, Error)]
pub enum ServerError {
    #[error("failed to bind TCP listener on {addr}: {source}")]
    Bind {
        addr: SocketAddr,
        source: std::io::Error,
    },
}

#[derive(Debug, Clone)]
pub struct AudioDeviceControl {
    pub selected_device: Arc<Mutex<Option<String>>>,
    pub active_device: Arc<Mutex<String>>,
    pub reopen_flag: Arc<AtomicBool>,
    pub available_devices: Arc<Mutex<Vec<String>>>,
    pub test_tone_frames: Arc<AtomicU32>,
}

impl Default for AudioDeviceControl {
    fn default() -> Self {
        Self {
            selected_device: Arc::new(Mutex::new(None)),
            active_device: Arc::new(Mutex::new("Default Output".into())),
            reopen_flag: Arc::new(AtomicBool::new(false)),
            available_devices: Arc::new(Mutex::new(Vec::new())),
            test_tone_frames: Arc::new(AtomicU32::new(0)),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub bind_ip: Ipv4Addr,
    pub port: u16,
    pub advertised_lan_ip: Ipv4Addr,
    pub session: SessionConfig,
    pub audio_device: AudioDeviceControl,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            bind_ip: Ipv4Addr::UNSPECIFIED,
            port: 8765,
            advertised_lan_ip: Ipv4Addr::LOCALHOST,
            session: SessionConfig::default(),
            audio_device: AudioDeviceControl::default(),
        }
    }
}

#[derive(Clone)]
pub struct AppState {
    pub session: SessionManager,
    pub fanout: AudioFanout,
    pub active_lan_ip: Arc<Mutex<Ipv4Addr>>,
    pub audio_device: AudioDeviceControl,
    pub port: u16,
    pub started_at: Instant,
}

#[derive(Debug, Deserialize)]
pub struct PublicSessionQuery {
    pub s: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthResponse {
    pub status: &'static str,
    pub uptime_sec: u64,
    pub listeners: u16,
}

pub struct ServerHandle {
    pub local_addr: SocketAddr,
    pub session: SessionManager,
    pub fanout: AudioFanout,
    pub active_lan_ip: Arc<Mutex<Ipv4Addr>>,
    shutdown_tx: Option<tokio::sync::oneshot::Sender<()>>,
}

impl ServerHandle {
    pub async fn shutdown(mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
    }
}

pub struct MdasServer;

impl MdasServer {
    pub async fn spawn(cfg: ServerConfig) -> Result<ServerHandle, ServerError> {
        let addr = SocketAddr::from((cfg.bind_ip, cfg.port));
        let listener = TcpListener::bind(addr)
            .await
            .map_err(|source| ServerError::Bind { addr, source })?;
        let local_addr = listener
            .local_addr()
            .map_err(|source| ServerError::Bind { addr, source })?;

        let session = SessionManager::new(cfg.session);
        let fanout = AudioFanout::new();
        let active_lan_ip = Arc::new(Mutex::new(cfg.advertised_lan_ip));

        let state = AppState {
            session: session.clone(),
            fanout: fanout.clone(),
            active_lan_ip: Arc::clone(&active_lan_ip),
            audio_device: cfg.audio_device,
            port: local_addr.port(),
            started_at: Instant::now(),
        };

        let app = Router::new()
            .route("/api/health", get(health_handler))
            .route("/api/session/public", get(public_session_handler))
            .route("/ws", get(ws_handler))
            .route("/host", get(host_dashboard_page))
            .route("/api/host/state", get(host_get_state))
            .route("/api/host/stream/{action}", post(host_set_state))
            .route("/api/host/regen-qr", post(host_regen_qr))
            .route("/api/host/pin", post(host_set_pin))
            .route("/api/host/nic", post(host_select_nic))
            .route("/api/host/audio-device", post(host_select_audio_device))
            .route("/api/host/test-tone", post(host_test_tone))
            .route("/api/host/kick/{id}", post(host_kick_device))
            .fallback(get(serve_static))
            .with_state(state);

        let (shutdown_tx, mut shutdown_rx) = tokio::sync::oneshot::channel::<()>();

        let make_svc = app.into_make_service_with_connect_info::<SocketAddr>();
        let nodelay_listener = listener.tap_io(|tcp_stream| {
            let _ = tcp_stream.set_nodelay(true);
        });

        tokio::spawn(async move {
            let server = axum::serve(nodelay_listener, make_svc).with_graceful_shutdown(async move {
                let _ = (&mut shutdown_rx).await;
            });
            if let Err(e) = server.await {
                tracing::error!("Axum server terminated with error: {e}");
            }
        });

        Ok(ServerHandle {
            local_addr,
            session,
            fanout,
            active_lan_ip,
            shutdown_tx: Some(shutdown_tx),
        })
    }
}

async fn health_handler(State(state): State<AppState>) -> impl IntoResponse {
    let snap = state
        .session
        .snapshot(&|id| state.fanout.dropped_count(id));
    Json(HealthResponse {
        status: "ok",
        uptime_sec: state.started_at.elapsed().as_secs(),
        listeners: snap.listener_count,
    })
}

async fn public_session_handler(
    Query(q): Query<PublicSessionQuery>,
    State(state): State<AppState>,
) -> impl IntoResponse {
    match state.session.public_info(q.s.as_deref()) {
        Some(info) => Json(info).into_response(),
        None => (StatusCode::NOT_FOUND, "Session not found").into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::Bytes;
    use futures_util::{SinkExt, StreamExt};
    use mdas_protocol::{
        decode_binary_frame, encode_audio_frame, encode_time_sync_req, AudioHeader, BinaryFrameRef,
        ClientControlMsg, ServerControlMsg, PROTOCOL_VERSION,
    };
    use tokio_tungstenite::tungstenite::Message as WsMsg;

    #[tokio::test]
    async fn full_ws_join_timesync_and_audio_stream_e2e() {
        let handle = MdasServer::spawn(ServerConfig {
            bind_ip: Ipv4Addr::LOCALHOST,
            port: 0,
            advertised_lan_ip: Ipv4Addr::LOCALHOST,
            session: SessionConfig::default(),
            ..Default::default()
        })
        .await
        .expect("spawn");

        let snap = handle.session.snapshot(&|_| 0);
        let ws_url = format!("ws://{}/ws", handle.local_addr);
        let (mut ws, _) = tokio_tungstenite::connect_async(&ws_url)
            .await
            .expect("connect");

        let join = ClientControlMsg::Join {
            protocol_version: PROTOCOL_VERSION,
            session_id: snap.session_id,
            join_token: Some(snap.join_token),
            reconnect_token: None,
            pin: None,
            nickname: "TestPhone".into(),
            client_platform: "Test".into(),
        };
        ws.send(WsMsg::Text(serde_json::to_string(&join).expect("json").into()))
            .await
            .expect("send join");

        let ack_msg = ws.next().await.expect("msg").expect("ws");
        let WsMsg::Text(ack_txt) = ack_msg else {
            panic!("expected JOIN_ACK text");
        };
        let parsed_ack: ServerControlMsg = serde_json::from_str(&ack_txt).expect("parse ack");
        assert!(matches!(parsed_ack, ServerControlMsg::JoinAck { device_id: 1, .. }));

        // Send binary TIME_SYNC_REQ
        let req = encode_time_sync_req(9, 123_456);
        ws.send(WsMsg::Binary(req)).await.expect("send sync");
        let sync_msg = ws.next().await.expect("sync resp").expect("ws");
        let WsMsg::Binary(sync_bytes) = sync_msg else {
            panic!("expected TIME_SYNC_RESP binary");
        };
        assert!(matches!(
            decode_binary_frame(&sync_bytes),
            Ok(BinaryFrameRef::TimeSyncResp { client_seq: 9, t1_us: 123_456, .. })
        ));

        // Broadcast an encoded audio packet
        let mut scratch = bytes::BytesMut::new();
        let pkt: Bytes = encode_audio_frame(
            &mut scratch,
            &AudioHeader {
                flags: 0,
                profile_id: 0,
                seq: 42,
                host_ts_us: 20_000,
            },
            &[1, 2, 3, 4],
        )
        .expect("pkt");
        handle.fanout.broadcast(&pkt);

        let aud_msg = ws.next().await.expect("audio").expect("ws");
        let WsMsg::Binary(aud_bytes) = aud_msg else {
            panic!("expected binary audio");
        };
        assert!(matches!(
            decode_binary_frame(&aud_bytes),
            Ok(BinaryFrameRef::Audio {
                header: AudioHeader { seq: 42, host_ts_us: 20_000, .. },
                opus_payload: &[1, 2, 3, 4]
            })
        ));

        handle.shutdown().await;
    }
}
