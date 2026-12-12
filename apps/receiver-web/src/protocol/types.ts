export const PROTOCOL_MAGIC = 0x4d44;
export const PROTOCOL_VERSION = 1;
export const AUDIO_HEADER_LEN = 20;
export const TIME_SYNC_REQ_LEN = 16;
export const TIME_SYNC_RESP_LEN = 32;
export const MAX_OPUS_PAYLOAD_LEN = 1500;

export const enum BinaryMsgType {
  AudioFrame = 0x01,
  TimeSyncReq = 0x02,
  TimeSyncResp = 0x03,
}

export const enum AudioFlags {
  SilenceDtx = 1 << 0,
  StreamDiscontinuity = 1 << 1,
}

export type StreamState = 'stopped' | 'streaming' | 'paused';

export interface AudioStreamConfig {
  sampleRateHz: number;
  channels: number;
  frameDurationMs: number;
  bitrateBps: number;
  recommendedGroupDelayMs: number;
}

export interface ParsedAudioFrame {
  kind: 'audio';
  flags: number;
  profileId: number;
  seq: number;
  hostTsUs: number;
  opusPayload: Uint8Array;
}

export interface ParsedTimeSyncResp {
  kind: 'time_sync_resp';
  clientSeq: number;
  t1Us: number;
  t2Us: number;
  t3Us: number;
}

export type ParsedBinaryMessage = ParsedAudioFrame | ParsedTimeSyncResp;

export type ClientControlMsg =
  | {
      type: 'JOIN';
      protocol_version: number;
      session_id: string;
      join_token: string | null;
      reconnect_token: string | null;
      pin: string | null;
      nickname: string;
      client_platform: string;
    }
  | {
      type: 'CLIENT_METRICS';
      rtt_ms: number;
      jitter_ms: number;
      buffer_ms: number;
      sync_error_ms: number;
      manual_cal_ms: number;
      reported_output_latency_ms: number;
      dropped_late_frames: number;
      muted: boolean;
    }
  | {
      type: 'LEAVE';
    };

export type ServerControlMsg =
  | {
      type: 'JOIN_ACK';
      device_id: number;
      reconnect_token: string;
      session_state: StreamState;
      audio_config: AudioStreamConfig;
      listener_count: number;
    }
  | {
      type: 'SESSION_STATUS';
      state: StreamState;
      listener_count: number;
      audio_config: AudioStreamConfig;
    }
  | {
      type: 'SYNC_PULSE';
      pulse_id: number;
      target_host_ts_us: number;
    }
  | {
      type: 'ERROR';
      code: string;
      message: string;
      fatal: boolean;
    };

export interface PublicSessionInfo {
  session_id: string;
  active: boolean;
  pin_required: boolean;
  state: StreamState;
  listener_count: number;
  max_listeners: number;
  audio_config: AudioStreamConfig;
}
