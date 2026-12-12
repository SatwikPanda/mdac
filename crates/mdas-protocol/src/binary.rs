use bytes::{BufMut, Bytes, BytesMut};

use crate::errors::ProtocolError;

pub const PROTOCOL_MAGIC: u16 = 0x4D44;
pub const PROTOCOL_VERSION: u8 = 1;
pub const AUDIO_HEADER_LEN: usize = 20;
pub const TIME_SYNC_REQ_LEN: usize = 16;
pub const TIME_SYNC_RESP_LEN: usize = 32;
pub const MAX_OPUS_PAYLOAD_LEN: usize = 1500;

pub const AUDIO_FLAG_SILENCE_DTX: u8 = 1 << 0;
pub const AUDIO_FLAG_STREAM_DISCONTINUITY: u8 = 1 << 1;

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryMsgType {
    AudioFrame = 0x01,
    TimeSyncReq = 0x02,
    TimeSyncResp = 0x03,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioHeader {
    pub flags: u8,
    pub profile_id: u8,
    pub seq: u32,
    pub host_ts_us: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryFrameRef<'a> {
    Audio {
        header: AudioHeader,
        opus_payload: &'a [u8],
    },
    TimeSyncReq {
        client_seq: u32,
        t1_us: u64,
    },
    TimeSyncResp {
        client_seq: u32,
        t1_us: u64,
        t2_us: u64,
        t3_us: u64,
    },
}

pub fn encode_audio_frame(
    buf: &mut BytesMut,
    header: &AudioHeader,
    opus_payload: &[u8],
) -> Result<Bytes, ProtocolError> {
    if opus_payload.len() > MAX_OPUS_PAYLOAD_LEN {
        return Err(ProtocolError::PayloadTooLarge(opus_payload.len()));
    }
    buf.clear();
    buf.reserve(AUDIO_HEADER_LEN + opus_payload.len());
    buf.put_u16(PROTOCOL_MAGIC);
    buf.put_u8(PROTOCOL_VERSION);
    buf.put_u8(BinaryMsgType::AudioFrame as u8);
    buf.put_u8(header.flags);
    buf.put_u8(header.profile_id);
    buf.put_u16(opus_payload.len() as u16);
    buf.put_u32(header.seq);
    buf.put_u64(header.host_ts_us);
    buf.put_slice(opus_payload);
    Ok(buf.split().freeze())
}

pub fn encode_time_sync_req(client_seq: u32, t1_us: u64) -> Bytes {
    let mut buf = BytesMut::with_capacity(TIME_SYNC_REQ_LEN);
    buf.put_u16(PROTOCOL_MAGIC);
    buf.put_u8(PROTOCOL_VERSION);
    buf.put_u8(BinaryMsgType::TimeSyncReq as u8);
    buf.put_u32(client_seq);
    buf.put_u64(t1_us);
    buf.freeze()
}

pub fn encode_time_sync_resp(client_seq: u32, t1_us: u64, t2_us: u64, t3_us: u64) -> Bytes {
    let mut buf = BytesMut::with_capacity(TIME_SYNC_RESP_LEN);
    buf.put_u16(PROTOCOL_MAGIC);
    buf.put_u8(PROTOCOL_VERSION);
    buf.put_u8(BinaryMsgType::TimeSyncResp as u8);
    buf.put_u32(client_seq);
    buf.put_u64(t1_us);
    buf.put_u64(t2_us);
    buf.put_u64(t3_us);
    buf.freeze()
}

pub fn decode_binary_frame(data: &[u8]) -> Result<BinaryFrameRef<'_>, ProtocolError> {
    if data.len() < 4 {
        return Err(ProtocolError::FrameTooShort(data.len()));
    }

    let magic = u16::from_be_bytes([data[0], data[1]]);
    if magic != PROTOCOL_MAGIC {
        return Err(ProtocolError::InvalidMagic(magic));
    }

    let version = data[2];
    if version != PROTOCOL_VERSION {
        return Err(ProtocolError::UnsupportedVersion(version));
    }

    let msg_type = data[3];
    match msg_type {
        x if x == BinaryMsgType::AudioFrame as u8 => {
            if data.len() < AUDIO_HEADER_LEN {
                return Err(ProtocolError::FrameTooShort(data.len()));
            }
            let flags = data[4];
            let profile_id = data[5];
            let payload_len = u16::from_be_bytes([data[6], data[7]]) as usize;
            if payload_len > MAX_OPUS_PAYLOAD_LEN {
                return Err(ProtocolError::PayloadTooLarge(payload_len));
            }
            let expected = AUDIO_HEADER_LEN + payload_len;
            if data.len() != expected {
                return Err(ProtocolError::LengthMismatch {
                    expected,
                    actual: data.len(),
                });
            }
            let seq = u32::from_be_bytes([data[8], data[9], data[10], data[11]]);
            let host_ts_us = u64::from_be_bytes([
                data[12], data[13], data[14], data[15], data[16], data[17], data[18], data[19],
            ]);
            Ok(BinaryFrameRef::Audio {
                header: AudioHeader {
                    flags,
                    profile_id,
                    seq,
                    host_ts_us,
                },
                opus_payload: &data[AUDIO_HEADER_LEN..],
            })
        }
        x if x == BinaryMsgType::TimeSyncReq as u8 => {
            if data.len() != TIME_SYNC_REQ_LEN {
                return Err(ProtocolError::LengthMismatch {
                    expected: TIME_SYNC_REQ_LEN,
                    actual: data.len(),
                });
            }
            let client_seq = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
            let t1_us = u64::from_be_bytes([
                data[8], data[9], data[10], data[11], data[12], data[13], data[14], data[15],
            ]);
            Ok(BinaryFrameRef::TimeSyncReq { client_seq, t1_us })
        }
        x if x == BinaryMsgType::TimeSyncResp as u8 => {
            if data.len() != TIME_SYNC_RESP_LEN {
                return Err(ProtocolError::LengthMismatch {
                    expected: TIME_SYNC_RESP_LEN,
                    actual: data.len(),
                });
            }
            let client_seq = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
            let t1_us = u64::from_be_bytes([
                data[8], data[9], data[10], data[11], data[12], data[13], data[14], data[15],
            ]);
            let t2_us = u64::from_be_bytes([
                data[16], data[17], data[18], data[19], data[20], data[21], data[22], data[23],
            ]);
            let t3_us = u64::from_be_bytes([
                data[24], data[25], data[26], data[27], data[28], data[29], data[30], data[31],
            ]);
            Ok(BinaryFrameRef::TimeSyncResp {
                client_seq,
                t1_us,
                t2_us,
                t3_us,
            })
        }
        other => Err(ProtocolError::UnknownMsgType(other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_frame_round_trip() {
        let mut scratch = BytesMut::new();
        let header = AudioHeader {
            flags: AUDIO_FLAG_STREAM_DISCONTINUITY,
            profile_id: 0,
            seq: 12345,
            host_ts_us: 999_888_777,
        };
        let payload = [1u8, 2, 3, 4, 5];
        let encoded = encode_audio_frame(&mut scratch, &header, &payload).expect("encode");
        assert_eq!(encoded.len(), AUDIO_HEADER_LEN + 5);

        let decoded = decode_binary_frame(&encoded).expect("decode");
        assert_eq!(
            decoded,
            BinaryFrameRef::Audio {
                header,
                opus_payload: &payload
            }
        );
    }

    #[test]
    fn time_sync_round_trip() {
        let req = encode_time_sync_req(77, 10_000);
        assert_eq!(
            decode_binary_frame(&req).expect("req"),
            BinaryFrameRef::TimeSyncReq {
                client_seq: 77,
                t1_us: 10_000
            }
        );

        let resp = encode_time_sync_resp(77, 10_000, 20_000, 20_050);
        assert_eq!(
            decode_binary_frame(&resp).expect("resp"),
            BinaryFrameRef::TimeSyncResp {
                client_seq: 77,
                t1_us: 10_000,
                t2_us: 20_000,
                t3_us: 20_050
            }
        );
    }

    #[test]
    fn rejects_corrupt_frames() {
        assert!(matches!(
            decode_binary_frame(&[0, 1]),
            Err(ProtocolError::FrameTooShort(2))
        ));
        let mut bad = encode_time_sync_req(1, 1).to_vec();
        bad[0] = 0x00;
        assert!(matches!(
            decode_binary_frame(&bad),
            Err(ProtocolError::InvalidMagic(_))
        ));
    }
}
