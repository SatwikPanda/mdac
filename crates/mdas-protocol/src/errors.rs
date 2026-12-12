use thiserror::Error;

#[derive(Debug, Error)]
pub enum ProtocolError {
    #[error("frame too short: {0} bytes")]
    FrameTooShort(usize),
    #[error("invalid protocol magic: 0x{0:04x}")]
    InvalidMagic(u16),
    #[error("unsupported protocol version: {0}")]
    UnsupportedVersion(u8),
    #[error("unknown binary message type: 0x{0:02x}")]
    UnknownMsgType(u8),
    #[error("opus payload too large: {0} bytes")]
    PayloadTooLarge(usize),
    #[error("length mismatch: expected {expected} bytes, got {actual}")]
    LengthMismatch { expected: usize, actual: usize },
}

pub mod error_codes {
    pub const AUTH_INVALID_TOKEN: &str = "E1001";
    pub const AUTH_PIN_REQUIRED: &str = "E1002";
    pub const AUTH_PIN_INVALID: &str = "E1003";
    pub const SESSION_FULL: &str = "E1004";
    pub const DEVICE_KICKED: &str = "E1005";
    pub const SESSION_ENDED: &str = "E1006";
    pub const VERSION_MISMATCH: &str = "E1007";
    pub const RATE_LIMITED: &str = "E1008";
}
