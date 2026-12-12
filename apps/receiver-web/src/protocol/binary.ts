import {
  AUDIO_HEADER_LEN,
  BinaryMsgType,
  MAX_OPUS_PAYLOAD_LEN,
  PROTOCOL_MAGIC,
  PROTOCOL_VERSION,
  TIME_SYNC_REQ_LEN,
  TIME_SYNC_RESP_LEN,
  type ParsedBinaryMessage,
} from './types';

export function encodeTimeSyncReq(clientSeq: number, t1Us: number): ArrayBuffer {
  const buf = new ArrayBuffer(TIME_SYNC_REQ_LEN);
  const view = new DataView(buf);
  view.setUint16(0, PROTOCOL_MAGIC, false);
  view.setUint8(2, PROTOCOL_VERSION);
  view.setUint8(3, BinaryMsgType.TimeSyncReq);
  view.setUint32(4, clientSeq >>> 0, false);
  view.setBigUint64(8, BigInt(Math.max(0, Math.round(t1Us))), false);
  return buf;
}

export function decodeBinaryMessage(buffer: ArrayBuffer): ParsedBinaryMessage | null {
  if (buffer.byteLength < 4) {
    return null;
  }

  const view = new DataView(buffer);
  const magic = view.getUint16(0, false);
  const version = view.getUint8(2);
  const msgType = view.getUint8(3);

  if (magic !== PROTOCOL_MAGIC || version !== PROTOCOL_VERSION) {
    return null;
  }

  if (msgType === BinaryMsgType.AudioFrame) {
    if (buffer.byteLength < AUDIO_HEADER_LEN) {
      return null;
    }
    const flags = view.getUint8(4);
    const profileId = view.getUint8(5);
    const payloadLen = view.getUint16(6, false);
    if (
      payloadLen > MAX_OPUS_PAYLOAD_LEN ||
      AUDIO_HEADER_LEN + payloadLen !== buffer.byteLength
    ) {
      return null;
    }
    const seq = view.getUint32(8, false);
    const hostTsUs = Number(view.getBigUint64(12, false));
    const opusPayload = new Uint8Array(buffer, AUDIO_HEADER_LEN, payloadLen);
    return {
      kind: 'audio',
      flags,
      profileId,
      seq,
      hostTsUs,
      opusPayload,
    };
  }

  if (msgType === BinaryMsgType.TimeSyncResp) {
    if (buffer.byteLength !== TIME_SYNC_RESP_LEN) {
      return null;
    }
    return {
      kind: 'time_sync_resp',
      clientSeq: view.getUint32(4, false),
      t1Us: Number(view.getBigUint64(8, false)),
      t2Us: Number(view.getBigUint64(16, false)),
      t3Us: Number(view.getBigUint64(24, false)),
    };
  }

  return null;
}
