import { describe, expect, it } from 'vitest';
import { decodeBinaryMessage, encodeTimeSyncReq } from './binary';
import {
  AUDIO_HEADER_LEN,
  BinaryMsgType,
  PROTOCOL_MAGIC,
  PROTOCOL_VERSION,
  TIME_SYNC_RESP_LEN,
} from './types';

describe('binary protocol codec', () => {
  it('encodes TIME_SYNC_REQ in big-endian format', () => {
    const buf = encodeTimeSyncReq(42, 1_234_567);
    const view = new DataView(buf);
    expect(buf.byteLength).toBe(16);
    expect(view.getUint16(0, false)).toBe(PROTOCOL_MAGIC);
    expect(view.getUint8(2)).toBe(PROTOCOL_VERSION);
    expect(view.getUint8(3)).toBe(BinaryMsgType.TimeSyncReq);
    expect(view.getUint32(4, false)).toBe(42);
    expect(Number(view.getBigUint64(8, false))).toBe(1_234_567);
  });

  it('decodes valid audio frame cleanly', () => {
    const payload = new Uint8Array([0xaa, 0xbb, 0xcc, 0xdd]);
    const buf = new ArrayBuffer(AUDIO_HEADER_LEN + payload.length);
    const view = new DataView(buf);
    view.setUint16(0, PROTOCOL_MAGIC, false);
    view.setUint8(2, PROTOCOL_VERSION);
    view.setUint8(3, BinaryMsgType.AudioFrame);
    view.setUint8(4, 0x02);
    view.setUint8(5, 0x00);
    view.setUint16(6, payload.length, false);
    view.setUint32(8, 9001, false);
    view.setBigUint64(12, 987_654_321n, false);
    new Uint8Array(buf, AUDIO_HEADER_LEN).set(payload);

    const parsed = decodeBinaryMessage(buf);
    expect(parsed).not.toBeNull();
    expect(parsed?.kind).toBe('audio');
    if (parsed?.kind === 'audio') {
      expect(parsed.flags).toBe(0x02);
      expect(parsed.seq).toBe(9001);
      expect(parsed.hostTsUs).toBe(987_654_321);
      expect(Array.from(parsed.opusPayload)).toEqual([0xaa, 0xbb, 0xcc, 0xdd]);
    }
  });

  it('decodes valid TIME_SYNC_RESP cleanly', () => {
    const buf = new ArrayBuffer(TIME_SYNC_RESP_LEN);
    const view = new DataView(buf);
    view.setUint16(0, PROTOCOL_MAGIC, false);
    view.setUint8(2, PROTOCOL_VERSION);
    view.setUint8(3, BinaryMsgType.TimeSyncResp);
    view.setUint32(4, 7, false);
    view.setBigUint64(8, 1000n, false);
    view.setBigUint64(16, 5000n, false);
    view.setBigUint64(24, 5100n, false);

    const parsed = decodeBinaryMessage(buf);
    expect(parsed).toEqual({
      kind: 'time_sync_resp',
      clientSeq: 7,
      t1Us: 1000,
      t2Us: 5000,
      t3Us: 5100,
    });
  });

  it('rejects malformed, truncated, or mismatched-length frames', () => {
    expect(decodeBinaryMessage(new ArrayBuffer(2))).toBeNull();

    const badMagic = encodeTimeSyncReq(1, 10);
    new DataView(badMagic).setUint16(0, 0x1234, false);
    expect(decodeBinaryMessage(badMagic)).toBeNull();

    const truncatedAudio = new ArrayBuffer(AUDIO_HEADER_LEN + 2);
    const view = new DataView(truncatedAudio);
    view.setUint16(0, PROTOCOL_MAGIC, false);
    view.setUint8(2, PROTOCOL_VERSION);
    view.setUint8(3, BinaryMsgType.AudioFrame);
    view.setUint16(6, 10, false); // claims 10 bytes, buffer only has 2
    expect(decodeBinaryMessage(truncatedAudio)).toBeNull();
  });
});
