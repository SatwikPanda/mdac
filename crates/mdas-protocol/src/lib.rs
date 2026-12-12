pub mod binary;
pub mod errors;
pub mod messages;

pub use binary::{
    decode_binary_frame, encode_audio_frame, encode_time_sync_req, encode_time_sync_resp,
    AudioHeader, BinaryFrameRef, BinaryMsgType, AUDIO_FLAG_SILENCE_DTX,
    AUDIO_FLAG_STREAM_DISCONTINUITY, AUDIO_HEADER_LEN, MAX_OPUS_PAYLOAD_LEN, PROTOCOL_MAGIC,
    PROTOCOL_VERSION, TIME_SYNC_REQ_LEN, TIME_SYNC_RESP_LEN,
};
pub use errors::{ProtocolError, error_codes};
pub use messages::{
    AudioStreamConfig, ClientControlMsg, PublicSessionInfo, ServerControlMsg, StreamState,
};
