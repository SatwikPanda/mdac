import {
  AudioFlags,
  PROTOCOL_VERSION,
  type AudioStreamConfig,
  type ClientControlMsg,
  type PublicSessionInfo,
  type ServerControlMsg,
  type StreamState,
} from '../protocol/types';
import { decodeBinaryMessage, encodeTimeSyncReq } from '../protocol/binary';
import { WorkerOpusDecoder } from '../audio/decoder';
import type { AudioRenderer, RendererStats } from '../audio/renderer';
import { TimeSyncEngine } from '../sync/timeSync';

export type ConnectionStatus =
  | 'idle'
  | 'connecting'
  | 'syncing'
  | 'playing'
  | 'paused'
  | 'reconnecting'
  | 'error'
  | 'ended';

export interface PairingParams {
  sessionId: string;
  joinToken: string | null;
}

export interface ClientSnapshot {
  status: ConnectionStatus;
  statusMessage: string;
  fatalError: boolean;
  pinRequired: boolean;
  deviceId: number | null;
  listenerCount: number;
  streamState: StreamState;
  audioConfig: AudioStreamConfig | null;
  rttMs: number;
  jitterMs: number;
  rendererStats: RendererStats;
  decodedFrames: number;
  decodeErrors: number;
  lastDecoderError: string | null;
}

export function extractPairingParamsFromHash(): PairingParams {
  const hash = window.location.hash.startsWith('#')
    ? window.location.hash.slice(1)
    : window.location.hash;
  const params = new URLSearchParams(hash);
  const sessionId = params.get('s') ?? '';
  const joinToken = params.get('t');

  if (sessionId || joinToken) {
    try {
      window.history.replaceState(null, '', window.location.pathname + window.location.search);
    } catch {
      // Ignore history restriction
    }
  }

  return { sessionId, joinToken };
}

export async function fetchPublicSessionInfo(sessionId: string): Promise<PublicSessionInfo | null> {
  const query = sessionId ? `?s=${encodeURIComponent(sessionId)}` : '';
  const res = await fetch(`/api/session/public${query}`);
  if (!res.ok) return null;
  return (await res.json()) as PublicSessionInfo;
}

export class ReceiverWsClient {
  private ws: WebSocket | null = null;
  private readonly timeSync: TimeSyncEngine;
  private readonly decoder: WorkerOpusDecoder;
  private readonly renderer: AudioRenderer;

  private pairing: PairingParams;
  private nickname = 'Listener';
  private pin: string | null = null;
  private reconnectToken: string | null = null;

  private status: ConnectionStatus = 'idle';
  private statusMessage = 'Ready to join';
  private fatalError = false;
  private pinRequired = false;
  private deviceId: number | null = null;
  private listenerCount = 0;
  private streamState: StreamState = 'stopped';
  private audioConfig: AudioStreamConfig | null = null;
  private decodedFrames = 0;
  private lastSeq: number | null = null;

  private syncSeq = 0;
  private syncTimer: number | null = null;
  private metricsTimer: number | null = null;
  private reconnectTimer: number | null = null;
  private reconnectAttempt = 0;
  private intentionallyClosed = false;
  private muted = false;
  private manualCalMs = 0;

  private readonly onSnapshot: (snap: ClientSnapshot) => void;

  constructor(
    pairing: PairingParams,
    timeSync: TimeSyncEngine,
    decoder: WorkerOpusDecoder,
    renderer: AudioRenderer,
    onSnapshot: (snap: ClientSnapshot) => void,
  ) {
    this.pairing = pairing;
    this.timeSync = timeSync;
    this.decoder = decoder;
    this.renderer = renderer;
    this.onSnapshot = onSnapshot;

    document.addEventListener('visibilitychange', this.handleVisibilityChange);
  }

  public connect(nickname: string, pin: string | null, pinRequired: boolean): void {
    this.nickname = nickname.trim() || 'Listener';
    this.pin = pin && pin.trim().length > 0 ? pin.trim() : null;
    this.pinRequired = pinRequired;
    this.intentionallyClosed = false;
    this.fatalError = false;
    this.reconnectAttempt = 0;
    this.openSocket();
  }

  public setMuted(muted: boolean): void {
    this.muted = muted;
    this.renderer.setMuted(muted);
  }

  public setManualCalMs(ms: number): void {
    this.manualCalMs = ms;
    this.renderer.setManualCalibrationMs(ms);
  }

  public getSnapshot(): ClientSnapshot {
    return {
      status: this.status,
      statusMessage: this.statusMessage,
      fatalError: this.fatalError,
      pinRequired: this.pinRequired,
      deviceId: this.deviceId,
      listenerCount: this.listenerCount,
      streamState: this.streamState,
      audioConfig: this.audioConfig,
      rttMs: this.timeSync.getLastRttMs(),
      jitterMs: this.timeSync.getJitterMs(),
      rendererStats: this.renderer.getStats(),
      decodedFrames: this.decodedFrames,
      decodeErrors: this.decoder.getErrorCount(),
      lastDecoderError: this.decoder.getLastError(),
    };
  }

  private emit(): void {
    this.onSnapshot(this.getSnapshot());
  }

  private openSocket(): void {
    if (this.ws) {
      this.ws.onclose = null;
      this.ws.close();
      this.ws = null;
    }

    const scheme = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
    const wsUrl = `${scheme}//${window.location.host}/ws`;

    this.status = this.reconnectAttempt > 0 ? 'reconnecting' : 'connecting';
    this.statusMessage =
      this.reconnectAttempt > 0 ? 'Reconnecting to host...' : 'Connecting to host...';
    this.emit();

    const ws = new WebSocket(wsUrl);
    ws.binaryType = 'arraybuffer';
    this.ws = ws;

    ws.onopen = () => {
      this.reconnectAttempt = 0;
      const joinMsg: ClientControlMsg = {
        type: 'JOIN',
        protocol_version: PROTOCOL_VERSION,
        session_id: this.pairing.sessionId,
        join_token: this.pairing.joinToken,
        reconnect_token: this.reconnectToken,
        pin: this.pin,
        nickname: this.nickname,
        client_platform: navigator.userAgent.slice(0, 64),
      };
      ws.send(JSON.stringify(joinMsg));
    };

    ws.onmessage = (ev: MessageEvent<ArrayBuffer | string>) => {
      if (typeof ev.data === 'string') {
        this.handleTextMessage(ev.data);
      } else if (ev.data instanceof ArrayBuffer) {
        this.handleBinaryMessage(ev.data);
      }
    };

    ws.onclose = () => {
      this.clearTimers();
      if (this.intentionallyClosed || this.fatalError) {
        return;
      }
      this.scheduleReconnect();
    };

    ws.onerror = () => {
      // onclose handles retry
    };
  }

  private handleTextMessage(raw: string): void {
    let msg: ServerControlMsg;
    try {
      msg = JSON.parse(raw) as ServerControlMsg;
    } catch {
      return;
    }

    if (msg.type === 'JOIN_ACK') {
      this.deviceId = msg.device_id;
      this.reconnectToken = msg.reconnect_token;
      this.sessionStorageSaveReconnect(msg.reconnect_token);
      this.streamState = msg.session_state;
      this.audioConfig = msg.audio_config;
      this.listenerCount = msg.listener_count;
      this.renderer.setGroupDelayMs(msg.audio_config.recommendedGroupDelayMs);
      this.status = 'syncing';
      this.statusMessage = 'Synchronizing clock...';
      this.runFastSyncBurst();
      this.startTimers();
      this.emit();
      return;
    }

    if (msg.type === 'SESSION_STATUS') {
      this.streamState = msg.state;
      this.listenerCount = msg.listener_count;
      this.audioConfig = msg.audio_config;
      this.renderer.setGroupDelayMs(msg.audio_config.recommendedGroupDelayMs);
      if (msg.state === 'paused') {
        this.status = 'paused';
        this.statusMessage = 'Host paused streaming';
      } else if (msg.state === 'stopped') {
        this.status = 'ended';
        this.statusMessage = 'Host stopped streaming';
      } else if (this.timeSync.isSynced()) {
        this.status = 'playing';
        this.statusMessage = 'Live audio active';
      }
      this.emit();
      return;
    }

    if (msg.type === 'ERROR') {
      if (msg.code === 'E1002' || msg.code === 'E1003') {
        this.pinRequired = true;
      }
      this.status = 'error';
      this.statusMessage = `${msg.code}: ${msg.message}`;
      this.fatalError = msg.fatal;
      if (msg.fatal) {
        this.intentionallyClosed = true;
        this.ws?.close();
      }
      this.emit();
    }
  }

  private handleBinaryMessage(buffer: ArrayBuffer): void {
    const parsed = decodeBinaryMessage(buffer);
    if (!parsed) return;

    if (parsed.kind === 'time_sync_resp') {
      const t4Us = performance.now() * 1000;
      this.timeSync.ingestResponse(parsed.t1Us, parsed.t2Us, parsed.t3Us, t4Us);
      this.renderer.setJitterMs(this.timeSync.getJitterMs());
      if (this.streamState === 'streaming' && this.status === 'syncing') {
        this.status = 'playing';
        this.statusMessage = 'Live audio active';
        this.emit();
      }
      return;
    }

    if (parsed.kind === 'audio') {
      const discontinuity =
        (parsed.flags & AudioFlags.StreamDiscontinuity) !== 0 ||
        (this.lastSeq !== null && parsed.seq !== (this.lastSeq + 1) >>> 0);
      this.lastSeq = parsed.seq;

      // Copy slice before worker transfer/decode
      const payloadCopy = new Uint8Array(parsed.opusPayload.byteLength);
      payloadCopy.set(parsed.opusPayload);

      void this.decoder
        .decodeFrame(payloadCopy)
        .then((decoded) => {
          if (!decoded) return;
          this.decodedFrames++;
          this.renderer.schedulePcm(
            decoded.channelData,
            decoded.sampleRate,
            parsed.hostTsUs,
            discontinuity,
          );
        })
        .catch(() => {
          // Ignore transient decode error on corrupt frame
        });
    }
  }

  private runFastSyncBurst(): void {
    let remaining = 10;
    const sendOne = () => {
      if (!this.ws || this.ws.readyState !== WebSocket.OPEN) return;
      this.ws.send(encodeTimeSyncReq(++this.syncSeq, performance.now() * 1000));
      remaining--;
      if (remaining > 0) {
        window.setTimeout(sendOne, 50);
      }
    };
    sendOne();
  }

  private startTimers(): void {
    this.clearTimers();
    this.syncTimer = window.setInterval(() => {
      if (this.ws?.readyState === WebSocket.OPEN) {
        this.ws.send(encodeTimeSyncReq(++this.syncSeq, performance.now() * 1000));
      }
    }, 2000);

    this.metricsTimer = window.setInterval(() => {
      if (this.ws?.readyState === WebSocket.OPEN) {
        const stats = this.renderer.getStats();
        const metrics: ClientControlMsg = {
          type: 'CLIENT_METRICS',
          rtt_ms: this.timeSync.getLastRttMs(),
          jitter_ms: this.timeSync.getJitterMs(),
          buffer_ms: stats.bufferMs,
          sync_error_ms: stats.syncErrorMs,
          manual_cal_ms: this.manualCalMs,
          reported_output_latency_ms: stats.reportedOutputLatencyMs,
          dropped_late_frames: stats.droppedLateFrames,
          muted: this.muted,
        };
        this.ws.send(JSON.stringify(metrics));
      }
      this.emit();
    }, 500);
  }

  private clearTimers(): void {
    if (this.syncTimer !== null) {
      clearInterval(this.syncTimer);
      this.syncTimer = null;
    }
    if (this.metricsTimer !== null) {
      clearInterval(this.metricsTimer);
      this.metricsTimer = null;
    }
    if (this.reconnectTimer !== null) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
  }

  private scheduleReconnect(): void {
    const delays = [250, 500, 1000, 2000, 5000];
    const delay = delays[Math.min(this.reconnectAttempt, delays.length - 1)];
    this.reconnectAttempt++;
    this.status = 'reconnecting';
    this.statusMessage = `Connection dropped. Retrying in ${(delay / 1000).toFixed(1)}s...`;
    this.emit();

    this.reconnectTimer = window.setTimeout(() => {
      this.renderer.flush();
      this.openSocket();
    }, delay);
  }

  private handleVisibilityChange = (): void => {
    if (document.visibilityState === 'visible' && !this.intentionallyClosed && !this.fatalError) {
      void this.renderer.unlockFromUserGesture();
      if (!this.ws || this.ws.readyState !== WebSocket.OPEN) {
        this.renderer.flush();
        this.openSocket();
      } else {
        this.renderer.flush();
        this.runFastSyncBurst();
      }
    }
  };

  private sessionStorageSaveReconnect(token: string): void {
    try {
      sessionStorage.setItem('mdas_reconnect_token', token);
    } catch {
      // Ignore storage errors in private mode
    }
  }

  public leave(): void {
    this.intentionallyClosed = true;
    this.clearTimers();
    if (this.ws?.readyState === WebSocket.OPEN) {
      const msg: ClientControlMsg = { type: 'LEAVE' };
      this.ws.send(JSON.stringify(msg));
    }
    this.ws?.close();
    this.ws = null;
    this.renderer.flush();
    this.status = 'ended';
    this.statusMessage = 'Left session';
    this.emit();
  }

  public dispose(): void {
    document.removeEventListener('visibilitychange', this.handleVisibilityChange);
    this.leave();
  }
}
