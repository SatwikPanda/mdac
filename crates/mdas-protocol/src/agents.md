# `crates/mdas-protocol/src/` — Protocol Source

## Purpose & Boundaries
Implements binary pack/unpack, JSON message schemas, and typed protocol error codes.

## Inventory
- `lib.rs` — Public module exports and constants (`PROTOCOL_MAGIC`, `PROTOCOL_VERSION`).
- `binary.rs` — 20-byte `AudioHeader` + `TimeSyncReq` (`0x02`) / `TimeSyncResp` (`0x03`) codecs and unit tests.
- `messages.rs` — `ClientControlMsg`, `ServerControlMsg`, `AudioStreamConfig`, `StreamState`, `PublicSessionInfo`.
- `errors.rs` — `ProtocolError` (`thiserror`) and `ERR_*` protocol error codes (`E1001`..`E1008`).

## Verification
- `cargo test -p mdas-protocol`
