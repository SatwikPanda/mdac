use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::Ordering;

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
    pub audio_devices: Vec<String>,
    pub active_audio_device: String,
    pub selected_audio_device: Option<String>,
    pub session: SessionSnapshot,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectAudioDeviceBody {
    pub device: Option<String>,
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

pub async fn host_select_audio_device(
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    State(state): State<AppState>,
    Json(body): Json<SelectAudioDeviceBody>,
) -> impl IntoResponse {
    if let Err(e) = require_loopback(addr) {
        return e.into_response();
    }
    {
        let mut g = state
            .audio_device
            .selected_device
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *g = body.device.and_then(|d| {
            let trimmed = d.trim().to_string();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            }
        });
    }
    state
        .audio_device
        .reopen_flag
        .store(true, Ordering::Relaxed);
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

pub async fn host_test_tone(
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    State(state): State<AppState>,
) -> impl IntoResponse {
    if let Err(e) = require_loopback(addr) {
        return e.into_response();
    }
    // 150 frames * 20ms = 3.0 seconds of dual-tone audio injected directly into Opus stream
    state
        .audio_device
        .test_tone_frames
        .store(150, Ordering::Relaxed);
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
    let audio_devices = state
        .audio_device
        .available_devices
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let active_audio_device = state
        .audio_device
        .active_device
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let selected_audio_device = state
        .audio_device
        .selected_device
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();

    HostDashboardPayload {
        pairing_url,
        qr_svg,
        active_ip: active_ip.to_string(),
        port: state.port,
        interfaces,
        audio_devices,
        active_audio_device,
        selected_audio_device,
        session,
    }
}

const HOST_DASHBOARD_HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="UTF-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1.0" />
  <title>MDAS Audio Host</title>
  <style>
    :root {
      color-scheme: dark;
      --bg: #0b0e14;
      --card: #141923;
      --surface: #0e131b;
      --border: #252e3f;
      --text: #eef2f7;
      --muted: #94a3b8;
      --blue: #2563eb;
      --blue-hover: #1d4ed8;
      --green: #16a34a;
      --amber: #d97706;
      --red: #dc2626;
    }
    * { box-sizing: border-box; }
    body {
      margin: 0;
      font-family: system-ui, -apple-system, 'Segoe UI', Roboto, sans-serif;
      background: var(--bg);
      color: var(--text);
      padding: 20px;
      user-select: none;
    }
    .topbar {
      max-width: 1020px;
      margin: 0 auto 16px;
      background: var(--card);
      border: 1px solid var(--border);
      border-radius: 14px;
      padding: 14px 18px;
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 16px;
      flex-wrap: wrap;
    }
    .brand-group { display: flex; align-items: center; gap: 12px; }
    .brand { font-weight: 800; font-size: 1.15rem; letter-spacing: 0.06em; }
    .spec { color: var(--muted); font-size: 0.82rem; }
    .pill {
      font-size: 0.74rem;
      font-weight: 700;
      padding: 4px 10px;
      border-radius: 999px;
      letter-spacing: 0.04em;
    }
    .pill-streaming { background: rgba(22, 163, 74, 0.22); color: #4ade80; }
    .pill-paused { background: rgba(217, 119, 6, 0.22); color: #fbbf24; }
    .pill-stopped { background: rgba(220, 38, 38, 0.22); color: #f87171; }
    .meter-wrap { display: flex; align-items: center; gap: 10px; min-width: 220px; }
    .meter-label { font-size: 0.76rem; color: var(--muted); white-space: nowrap; }
    .meter-track {
      flex: 1;
      height: 10px;
      background: var(--surface);
      border: 1px solid var(--border);
      border-radius: 999px;
      overflow: hidden;
    }
    .meter-fill {
      height: 100%;
      width: 0%;
      background: linear-gradient(90deg, #22c55e 0%, #eab308 75%, #ef4444 100%);
      transition: width 90ms linear;
    }
    .wrap {
      max-width: 1020px;
      margin: 0 auto;
      display: grid;
      grid-template-columns: 310px 1fr;
      gap: 16px;
    }
    @media (max-width: 780px) { .wrap { grid-template-columns: 1fr; } }
    .card {
      background: var(--card);
      border: 1px solid var(--border);
      border-radius: 14px;
      padding: 18px;
      display: flex;
      flex-direction: column;
      gap: 12px;
    }
    h2 { margin: 0; font-size: 1.02rem; }
    .qr-box {
      background: #fff;
      padding: 12px;
      border-radius: 12px;
      display: flex;
      justify-content: center;
      align-items: center;
    }
    .qr-box svg { width: 236px; height: 236px; display: block; }
    .url {
      user-select: text;
      word-break: break-all;
      font-family: ui-monospace, Consolas, monospace;
      font-size: 0.75rem;
      color: #93c5fd;
      background: var(--surface);
      border: 1px solid var(--border);
      padding: 8px 10px;
      border-radius: 8px;
    }
    .row { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; }
    button, select, input {
      background: var(--surface);
      color: var(--text);
      border: 1px solid #2e3a4f;
      border-radius: 8px;
      padding: 8px 12px;
      font-size: 0.86rem;
    }
    select { width: 100%; }
    button { cursor: pointer; font-weight: 600; transition: background 120ms ease; }
    button:hover { background: #1a2232; }
    .btn-primary { background: var(--blue); border-color: var(--blue); color: #fff; }
    .btn-primary:hover { background: var(--blue-hover); }
    .btn-warn { background: #92400e; border-color: #b45309; color: #fff; }
    .btn-warn:hover { background: #b45309; }
    .btn-danger { background: var(--red); border-color: var(--red); color: #fff; padding: 5px 10px; font-size: 0.78rem; }
    .btn-danger:hover { background: #b91c1c; }
    .section-label { font-size: 0.78rem; color: var(--muted); font-weight: 600; text-transform: uppercase; letter-spacing: 0.04em; margin-top: 4px; }
    table { width: 100%; border-collapse: collapse; font-size: 0.82rem; }
    th, td { text-align: left; padding: 8px 6px; border-bottom: 1px solid var(--border); }
    th { color: var(--muted); font-weight: 600; }
    .muted { color: var(--muted); font-size: 0.84rem; }
    .footer-tip {
      margin-top: auto;
      padding-top: 10px;
      border-top: 1px solid var(--border);
      font-size: 0.78rem;
      color: var(--muted);
      line-height: 1.4;
    }
  </style>
</head>
<body>
  <header class="topbar">
    <div class="brand-group">
      <span class="brand">MDAS HOST</span>
      <span id="stateBadge" class="pill pill-streaming">STREAMING</span>
      <span class="spec" id="specLine">48 kHz Stereo · 128 kbps Opus · Auto Sync: 300 ms</span>
    </div>
    <div class="meter-wrap">
      <span class="meter-label">System Audio</span>
      <div class="meter-track"><div id="meterFill" class="meter-fill"></div></div>
    </div>
  </header>

  <div class="wrap">
    <section class="card">
      <h2>Pair Mobile Listeners</h2>
      <div class="qr-box" id="qr"></div>
      <div class="url" id="url"></div>
      <div class="row">
        <button id="copyBtn" class="btn-primary" onclick="copyUrl()">Copy Join URL</button>
        <button onclick="post('/api/host/regen-qr')">Regenerate QR</button>
      </div>
      <div class="section-label">Broadcast Network Interface</div>
      <select id="nic" onchange="selectNic(this.value)"></select>
      <div class="section-label">Audio Capture Device (<span id="activeDevLabel">Default</span>)</div>
      <select id="audioDev" onchange="selectAudioDev(this.value)"></select>
    </section>

    <section class="card">
      <div class="row" style="justify-content: space-between;">
        <h2>Session Controls</h2>
        <span class="muted"><strong id="count">0</strong> / <span id="maxCount">25</span> listening <span id="pinFlag"></span></span>
      </div>

      <div class="row">
        <button class="btn-primary" onclick="post('/api/host/stream/start')">Start / Resume</button>
        <button class="btn-warn" onclick="post('/api/host/stream/pause')">Pause</button>
        <button onclick="post('/api/host/stream/stop')">Stop Session</button>
        <button onclick="post('/api/host/test-tone')">Broadcast 3s Test Tone</button>
        <button id="testRxBtn" onclick="toggleTestReceiver()">Test Receiver in App</button>
      </div>

      <div id="testRxWrap" style="display:none; border:1px solid #252e3f; border-radius:12px; overflow:hidden; background:#0b0e14;">
        <div style="display:flex; justify-content:space-between; align-items:center; padding:8px 12px; background:#0e131b; border-bottom:1px solid #252e3f; font-size:0.8rem;">
          <strong>Built-In Receiver Tester (Uses exact same WebSocket + WASM Opus player)</strong>
          <button onclick="toggleTestReceiver()" style="padding:4px 8px; font-size:0.75rem;">Close</button>
        </div>
        <iframe id="testRxFrame" title="MDAS Receiver Tester" style="width:100%; height:440px; border:none;"></iframe>
      </div>

      <div class="section-label">Optional Access PIN</div>
      <div class="row">
        <input id="pinInput" type="text" inputmode="numeric" placeholder="4-digit PIN (blank = open)" maxlength="8" />
        <button onclick="setPin()">Apply PIN</button>
        <button onclick="clearPin()">Clear PIN</button>
      </div>

      <div class="section-label">Connected Receivers</div>
      <table>
        <thead>
          <tr><th>Device</th><th>IP</th><th>RTT</th><th>Jitter</th><th>Buffer</th><th>BT Cal</th><th>Drops</th><th></th></tr>
        </thead>
        <tbody id="receivers"></tbody>
      </table>

      <div class="footer-tip">
        Offline Wi-Fi Tip: Ensure phones are on the same Wi-Fi network (not Guest/AP-isolated) and allow inbound port <strong id="portTip">8765</strong> in Windows Firewall on Private networks.
      </div>
    </section>
  </div>

  <script>
    let latestUrl = '';
    let latestLocalReceiverUrl = '';
    let testRxOpen = false;
    function toggleTestReceiver() {
      testRxOpen = !testRxOpen;
      const wrap = document.getElementById('testRxWrap');
      const frame = document.getElementById('testRxFrame');
      const btn = document.getElementById('testRxBtn');
      if (testRxOpen) {
        wrap.style.display = 'block';
        btn.textContent = 'Hide Test Receiver';
        if (latestLocalReceiverUrl) frame.src = latestLocalReceiverUrl;
      } else {
        wrap.style.display = 'none';
        btn.textContent = 'Test Receiver in App';
        frame.src = 'about:blank';
      }
    }
    async function refresh() {
      try {
        const res = await fetch('/api/host/state');
        if (res.ok) render(await res.json());
      } catch {}
    }
    async function post(path, body) {
      const res = await fetch(path, {
        method: 'POST',
        headers: body ? { 'Content-Type': 'application/json' } : {},
        body: body ? JSON.stringify(body) : undefined
      });
      if (res.ok) render(await res.json());
    }
    function copyUrl() {
      navigator.clipboard?.writeText(latestUrl);
      const btn = document.getElementById('copyBtn');
      btn.textContent = 'Copied!';
      setTimeout(() => { btn.textContent = 'Copy Join URL'; }, 1400);
    }
    function setPin() { post('/api/host/pin', { pin: document.getElementById('pinInput').value }); }
    function clearPin() { document.getElementById('pinInput').value = ''; post('/api/host/pin', { pin: null }); }
    function selectNic(ipv4) { post('/api/host/nic', { ipv4 }); }
    function selectAudioDev(dev) { post('/api/host/audio-device', { device: dev || null }); }
    function esc(s) {
      return String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
    }
    function render(data) {
      if (latestUrl !== data.pairingUrl) {
        latestUrl = data.pairingUrl;
        latestLocalReceiverUrl = window.location.origin + '/#s=' + encodeURIComponent(data.session.sessionId) + '&t=' + encodeURIComponent(data.session.joinToken);
        document.getElementById('qr').innerHTML = data.qrSvg;
        document.getElementById('url').textContent = data.pairingUrl;
        if (testRxOpen) {
          document.getElementById('testRxFrame').src = latestLocalReceiverUrl;
        }
      }
      document.getElementById('portTip').textContent = data.port;

      const badge = document.getElementById('stateBadge');
      const st = data.session.state;
      badge.textContent = st.toUpperCase();
      badge.className = 'pill ' + (st === 'streaming' ? 'pill-streaming' : st === 'paused' ? 'pill-paused' : 'pill-stopped');

      const pct = Math.min(100, Math.round((data.session.peakLevel || 0) * 100));
      document.getElementById('meterFill').style.width = pct + '%';

      document.getElementById('count').textContent = data.session.listenerCount;
      document.getElementById('maxCount').textContent = data.session.maxListeners;
      document.getElementById('pinFlag').textContent = data.session.pinEnabled ? '· PIN Protected' : '';

      const nic = document.getElementById('nic');
      nic.innerHTML = data.interfaces.length === 0
        ? `<option value="${esc(data.activeIp)}">Loopback (${esc(data.activeIp)})</option>`
        : data.interfaces.map(i => `<option value="${esc(i.ipv4)}" ${i.ipv4 === data.activeIp ? 'selected' : ''}>${esc(i.name)} (${esc(i.ipv4)})</option>`).join('');

      document.getElementById('activeDevLabel').textContent = data.activeAudioDevice || 'Default';
      const audioSel = document.getElementById('audioDev');
      const curSel = data.selectedAudioDevice || '';
      const opts = [`<option value="" ${curSel === '' ? 'selected' : ''}>All System Audio (Windows Process Loopback — Auto)</option>`]
        .concat((data.audioDevices || []).map(d => `<option value="${esc(d)}" ${curSel === d ? 'selected' : ''}>${esc(d)}</option>`));
      document.getElementById('specLine').textContent = `48 kHz Stereo · 128 kbps Opus · Auto Sync: ${data.session.audioConfig?.recommendedGroupDelayMs ?? 200} ms`;
      if (audioSel.dataset.sig !== JSON.stringify([curSel, data.audioDevices, data.activeAudioDevice])) {
        audioSel.dataset.sig = JSON.stringify([curSel, data.audioDevices, data.activeAudioDevice]);
        audioSel.innerHTML = opts.join('');
      }

      const tbody = document.getElementById('receivers');
      tbody.innerHTML = data.session.receivers.length === 0
        ? '<tr><td colspan="8" class="muted">No phones connected yet. Scan the QR code with a phone camera.</td></tr>'
        : data.session.receivers.map(r => `
          <tr>
            <td><strong>${esc(r.nickname)}</strong>${r.muted ? ' (Muted)' : ''}</td>
            <td>${esc(r.ip)}</td>
            <td>${r.rttMs.toFixed(1)} ms</td>
            <td>${r.jitterMs.toFixed(1)} ms</td>
            <td>${r.bufferMs.toFixed(0)} ms</td>
            <td>${r.manualCalMs} ms</td>
            <td>${r.droppedTxFrames}</td>
            <td><button class="btn-danger" onclick="post('/api/host/kick/${r.deviceId}')">Kick</button></td>
          </tr>`).join('');
    }
    refresh();
    setInterval(refresh, 250);
  </script>
</body>
</html>
"#;
