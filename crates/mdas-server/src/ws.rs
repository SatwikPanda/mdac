use std::net::SocketAddr;
use std::time::Duration;

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        ConnectInfo, State,
    },
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
};
use futures_util::{SinkExt, StreamExt};
use mdas_protocol::{
    decode_binary_frame, encode_time_sync_resp, error_codes, BinaryFrameRef, ClientControlMsg,
    ServerControlMsg, PROTOCOL_VERSION,
};

use crate::server::AppState;
use crate::session::ControlBroadcast;

pub async fn ws_handler(
    ws: WebSocketUpgrade,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    State(state): State<AppState>,
) -> impl IntoResponse {
    if !validate_same_host_origin(&headers) {
        return (StatusCode::FORBIDDEN, "Invalid Origin").into_response();
    }

    ws.max_message_size(4096)
        .on_upgrade(move |socket| handle_ws_connection(socket, addr, state))
        .into_response()
}

fn validate_same_host_origin(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get("origin").and_then(|v| v.to_str().ok()) else {
        return true; // Non-browser clients / native WS clients omit Origin
    };
    let Some(host) = headers.get("host").and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let origin_host = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
        .unwrap_or("");
    origin_host.eq_ignore_ascii_case(host)
}

async fn handle_ws_connection(mut socket: WebSocket, addr: SocketAddr, state: AppState) {
    // Require authenticated JOIN within 3 seconds
    let join_res = tokio::time::timeout(Duration::from_secs(3), async {
        while let Some(Ok(msg)) = socket.recv().await {
            if let Message::Text(txt) = msg {
                if let Ok(ClientControlMsg::Join {
                    protocol_version,
                    session_id,
                    join_token,
                    reconnect_token,
                    pin,
                    nickname,
                    client_platform,
                }) = serde_json::from_str::<ClientControlMsg>(&txt)
                {
                    return Some((
                        protocol_version,
                        session_id,
                        join_token,
                        reconnect_token,
                        pin,
                        nickname,
                        client_platform,
                    ));
                }
            }
        }
        None
    })
    .await;

    let Some(Some((
        protocol_version,
        session_id,
        join_token,
        reconnect_token,
        pin,
        nickname,
        client_platform,
    ))) = join_res.ok()
    else {
        let _ = socket.close().await;
        return;
    };

    if protocol_version != PROTOCOL_VERSION {
        let err = ServerControlMsg::Error {
            code: error_codes::VERSION_MISMATCH.into(),
            message: "Unsupported protocol version.".into(),
            fatal: true,
        };
        let _ = send_json(&mut socket, &err).await;
        let _ = socket.close().await;
        return;
    }

    let auth = state.session.authenticate_join(
        addr.ip(),
        &session_id,
        join_token.as_deref(),
        reconnect_token.as_deref(),
        pin.as_deref(),
        &nickname,
        &client_platform,
    );

    let (device_id, new_reconnect, session_state, audio_config, listener_count) = match auth {
        Ok(ok) => ok,
        Err(e) => {
            let err = ServerControlMsg::Error {
                code: e.code.into(),
                message: e.message,
                fatal: e.fatal,
            };
            let _ = send_json(&mut socket, &err).await;
            let _ = socket.close().await;
            return;
        }
    };

    let ack = ServerControlMsg::JoinAck {
        device_id,
        reconnect_token: new_reconnect,
        session_state,
        audio_config,
        listener_count,
    };
    if send_json(&mut socket, &ack).await.is_err() {
        state.session.remove_device(device_id);
        return;
    }

    let audio_queue = state.fanout.register_client(device_id);
    let mut ctrl_rx = state.session.subscribe_control();
    let (mut sender, mut receiver) = socket.split();

    // Channel for immediate fast-path SNTP responses from recv loop to writer
    let (direct_tx, mut direct_rx) = tokio::sync::mpsc::channel::<Message>(16);

    let writer_task = tokio::spawn(async move {
        loop {
            tokio::select! {
                biased;
                Some(direct_msg) = direct_rx.recv() => {
                    if sender.send(direct_msg).await.is_err() {
                        break;
                    }
                }
                maybe_audio = audio_queue.pop() => {
                    match maybe_audio {
                        Some(pkt) => {
                            if sender.send(Message::Binary(pkt)).await.is_err() {
                                break;
                            }
                        }
                        None => break,
                    }
                }
                ctrl = ctrl_rx.recv() => {
                    match ctrl {
                        Ok(ControlBroadcast::KickDevice(kicked_id)) if kicked_id == device_id => {
                            let msg = ServerControlMsg::Error {
                                code: error_codes::DEVICE_KICKED.into(),
                                message: "Removed by host.".into(),
                                fatal: true,
                            };
                            if let Ok(json) = serde_json::to_string(&msg) {
                                let _ = sender.send(Message::Text(json.into())).await;
                            }
                            let _ = sender.close().await;
                            break;
                        }
                        Ok(ControlBroadcast::Status(status_msg)) => {
                            if let Ok(json) = serde_json::to_string(&status_msg) {
                                if sender.send(Message::Text(json.into())).await.is_err() {
                                    break;
                                }
                            }
                        }
                        Ok(ControlBroadcast::KickDevice(_)) => {}
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
            }
        }
    });

    // Reader loop with 12-second liveness timeout
    loop {
        let next = tokio::time::timeout(Duration::from_secs(12), receiver.next()).await;
        match next {
            Ok(Some(Ok(Message::Binary(bin)))) => {
                if let Ok(BinaryFrameRef::TimeSyncReq { client_seq, t1_us }) =
                    decode_binary_frame(&bin)
                {
                    let t2_us = state.session.host_now_us();
                    state.session.touch_device(device_id);
                    let t3_us = state.session.host_now_us();
                    let resp = encode_time_sync_resp(client_seq, t1_us, t2_us, t3_us);
                    if direct_tx.try_send(Message::Binary(resp)).is_err() {
                        break;
                    }
                }
            }
            Ok(Some(Ok(Message::Text(txt)))) => {
                if let Ok(ctrl) = serde_json::from_str::<ClientControlMsg>(&txt) {
                    match ctrl {
                        ClientControlMsg::ClientMetrics {
                            rtt_ms,
                            jitter_ms,
                            buffer_ms,
                            sync_error_ms,
                            manual_cal_ms,
                            reported_output_latency_ms,
                            dropped_late_frames,
                            muted,
                        } => {
                            state.session.update_metrics(
                                device_id,
                                rtt_ms,
                                jitter_ms,
                                buffer_ms,
                                sync_error_ms,
                                manual_cal_ms,
                                reported_output_latency_ms,
                                dropped_late_frames,
                                muted,
                            );
                        }
                        ClientControlMsg::Leave => break,
                        ClientControlMsg::Join { .. } => {}
                    }
                }
            }
            Ok(Some(Ok(Message::Close(_)))) | Ok(None) | Ok(Some(Err(_))) | Err(_) => break,
            Ok(Some(Ok(Message::Ping(_)))) | Ok(Some(Ok(Message::Pong(_)))) => {
                state.session.touch_device(device_id);
            }
        }
    }

    state.fanout.unregister_client(device_id);
    state.session.remove_device(device_id);
    writer_task.abort();
}

async fn send_json(socket: &mut WebSocket, msg: &ServerControlMsg) -> Result<(), ()> {
    let text = serde_json::to_string(msg).map_err(|_| ())?;
    socket.send(Message::Text(text.into())).await.map_err(|_| ())
}
