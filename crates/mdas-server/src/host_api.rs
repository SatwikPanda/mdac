use std::net::{Ipv4Addr, SocketAddr};

use axum::{
    extract::{ConnectInfo, Path, State},
    http::StatusCode,
    response::{Html, IntoResponse},
    Json,
};
use mdas_net::{render_pairing_qr_svg, LanInterface};
use mdas_protocol::StreamState;
use serde::{Deserialize, Serialize};

use crate::server::AppState;
use crate::session::SessionSnapshot;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostDashboardPayload {
    pub pairing_url: String,
    pub qr_svg: String,
    pub active_ip: String,
    pub port: u16,
    pub interfaces: Vec<LanInterface>,
    pub session: SessionSnapshot,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetPinBody {
    pub pin: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectNicBody {
    pub ipv4: String,
}

fn require_loopback(addr: SocketAddr) -> Result<(), (StatusCode, &'static str)> {
    if addr.ip().is_loopback() {
        Ok(())
    } else {
        Err((StatusCode::FORBIDDEN, "Host controls are restricted to loopback."))
    }
}

pub async fn host_dashboard_page(
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
) -> impl IntoResponse {
    if let Err(e) = require_loopback(addr) {
        return e.into_response();
    }
    Html(HOST_DASHBOARD_HTML).into_response()
}

pub async fn host_get_state(
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    State(state): State<AppState>,
) -> impl IntoResponse {
    if let Err(e) = require_loopback(addr) {
        return e.into_response();
    }
    Json(build_payload(&state)).into_response()
}

pub async fn host_set_state(
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Path(action): Path<String>,
    State(state): State<AppState>,
) -> impl IntoResponse {
    if let Err(e) = require_loopback(addr) {
        return e.into_response();
    }
    let next = match action.as_str() {
        "start" | "resume" => StreamState::Streaming,
        "pause" => StreamState::Paused,
        "stop" => StreamState::Stopped,
        _ => return (StatusCode::BAD_REQUEST, "Unknown action").into_response(),
    };
    state.session.set_stream_state(next);
    Json(build_payload(&state)).into_response()
}

pub async fn host_regen_qr(
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    State(state): State<AppState>,
) -> impl IntoResponse {
    if let Err(e) = require_loopback(addr) {
        return e.into_response();
    }
    state.session.regenerate_join_token();
    Json(build_payload(&state)).into_response()
}

pub async fn host_set_pin(
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    State(state): State<AppState>,
    Json(body): Json<SetPinBody>,
) -> impl IntoResponse {
    if let Err(e) = require_loopback(addr) {
        return e.into_response();
    }
    state.session.set_pin(body.pin);
    Json(build_payload(&state)).into_response()
}

pub async fn host_select_nic(
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    State(state): State<AppState>,
    Json(body): Json<SelectNicBody>,
) -> impl IntoResponse {
    if let Err(e) = require_loopback(addr) {
        return e.into_response();
    }
    let Ok(ip) = body.ipv4.parse::<Ipv4Addr>() else {
        return (StatusCode::BAD_REQUEST, "Invalid IPv4").into_response();
    };
    {
        let mut g = state.active_lan_ip.lock().unwrap_or_else(|e| e.into_inner());
        *g = ip;
    }
    Json(build_payload(&state)).into_response()
}

pub async fn host_kick_device(
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Path(device_id): Path<u32>,
    State(state): State<AppState>,
) -> impl IntoResponse {
    if let Err(e) = require_loopback(addr) {
        return e.into_response();
    }
    state.session.kick_device(device_id);
    Json(build_payload(&state)).into_response()
}

fn build_payload(state: &AppState) -> HostDashboardPayload {
    let active_ip = *state
        .active_lan_ip
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let interfaces = mdas_net::discover_lan_interfaces().unwrap_or_default();
    let pairing_url = state.session.pairing_url(active_ip, state.port);
    let qr_svg = render_pairing_qr_svg(&pairing_url).unwrap_or_default();
    let session = state
        .session
        .snapshot(&|id| state.fanout.dropped_count(id));

    HostDashboardPayload {
        pairing_url,
        qr_svg,
        active_ip: active_ip.to_string(),
        port: state.port,
        interfaces,
        session,
    }
}

const HOST_DASHBOARD_HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="UTF-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1.0" />
  <title>MDAS Host Dashboard</title>
  <style>
    :root { color-scheme: dark; }
    body { margin: 0; font-family: system-ui, sans-serif; background: #0b0e14; color: #eef2f7; padding: 24px; }
    .wrap { max-width: 960px; margin: 0 auto; display: grid; grid-template-columns: 300px 1fr; gap: 20px; }
    @media (max-width: 780px) { .wrap { grid-template-columns: 1fr; } }
    .card { background: #151a24; border: 1px solid #252e3f; border-radius: 14px; padding: 18px; }
    h1, h2 { margin: 0 0 12px; font-size: 1.1rem; }
    .qr-box { background: #fff; padding: 12px; border-radius: 12px; display: flex; justify-content: center; }
    .qr-box svg { width: 240px; height: 240px; }
    .url { word-break: break-all; font-family: monospace; font-size: 0.78rem; color: #93c5fd; margin: 10px 0; }
    .row { display: flex; gap: 8px; flex-wrap: wrap; margin-top: 10px; }
    button, select, input { background: #0e131b; color: #eef2f7; border: 1px solid #2e3a4f; border-radius: 8px; padding: 8px 12px; font-size: 0.88rem; }
    button { cursor: pointer; font-weight: 600; }
    .btn-primary { background: #2563eb; border-color: #2563eb; }
    .btn-danger { background: #dc2626; border-color: #dc2626; padding: 4px 8px; font-size: 0.78rem; }
    table { width: 100%; border-collapse: collapse; font-size: 0.85rem; margin-top: 12px; }
    th, td { text-align: left; padding: 8px 6px; border-bottom: 1px solid #252e3f; }
    .muted { color: #98a4b8; font-size: 0.85rem; }
  </style>
</head>
<body>
  <div class="wrap">
    <div class="card">
      <h1>Scan QR to Listen</h1>
      <div class="qr-box" id="qr"></div>
      <div class="url" id="url"></div>
      <div class="row">
        <button onclick="copyUrl()">Copy URL</button>
        <button onclick="post('/api/host/regen-qr')">Regenerate QR</button>
      </div>
      <div class="row">
        <select id="nic" onchange="selectNic(this.value)"></select>
      </div>
    </div>
    <div class="card">
      <h2>Session Controls (<span id="state">-</span> | <span id="count">0</span> listeners)</h2>
      <div class="row">
        <button class="btn-primary" onclick="post('/api/host/stream/start')">Start / Resume</button>
        <button onclick="post('/api/host/stream/pause')">Pause</button>
        <button onclick="post('/api/host/stream/stop')">Stop</button>
      </div>
      <div class="row">
        <input id="pinInput" type="text" placeholder="Optional 4-digit PIN" maxlength="8" />
        <button onclick="setPin()">Apply PIN</button>
        <button onclick="clearPin()">Clear PIN</button>
      </div>
      <table>
        <thead>
          <tr><th>Device</th><th>IP</th><th>RTT</th><th>Buffer</th><th>BT Cal</th><th>Tx Drops</th><th></th></tr>
        </thead>
        <tbody id="receivers"></tbody>
      </table>
    </div>
  </div>
  <script>
    let latestUrl = '';
    async function refresh() {
      const res = await fetch('/api/host/state');
      if (!res.ok) return;
      render(await res.json());
    }
    async function post(path, body) {
      const res = await fetch(path, {
        method: 'POST',
        headers: body ? { 'Content-Type': 'application/json' } : {},
        body: body ? JSON.stringify(body) : undefined
      });
      if (res.ok) render(await res.json());
    }
    function copyUrl() { navigator.clipboard?.writeText(latestUrl); }
    function setPin() { post('/api/host/pin', { pin: document.getElementById('pinInput').value }); }
    function clearPin() { document.getElementById('pinInput').value = ''; post('/api/host/pin', { pin: null }); }
    function selectNic(ipv4) { post('/api/host/nic', { ipv4 }); }
    function render(data) {
      if (latestUrl !== data.pairingUrl) {
        latestUrl = data.pairingUrl;
        document.getElementById('qr').innerHTML = data.qrSvg;
        document.getElementById('url').textContent = data.pairingUrl;
      }
      document.getElementById('state').textContent = data.session.state.toUpperCase() + (data.session.pinEnabled ? ' (PIN ON)' : '');
      document.getElementById('count').textContent = data.session.listenerCount;
      const nic = document.getElementById('nic');
      nic.innerHTML = data.interfaces.map(i => `<option value="${i.ipv4}" ${i.ipv4 === data.activeIp ? 'selected' : ''}>${i.name} (${i.ipv4})</option>`).join('');
      const tbody = document.getElementById('receivers');
      tbody.innerHTML = data.session.receivers.length === 0
        ? '<tr><td colspan="7" class="muted">No phones connected yet. Scan the QR code.</td></tr>'
        : data.session.receivers.map(r => `
          <tr>
            <td>${r.nickname}</td>
            <td>${r.ip}</td>
            <td>${r.rttMs.toFixed(1)} ms</td>
            <td>${r.bufferMs.toFixed(0)} ms</td>
            <td>${r.manualCalMs} ms</td>
            <td>${r.droppedTxFrames}</td>
            <td><button class="btn-danger" onclick="post('/api/host/kick/${r.deviceId}')">Kick</button></td>
          </tr>`).join('');
    }
    refresh();
    setInterval(refresh, 1000);
  </script>
</body>
</html>
"#;
