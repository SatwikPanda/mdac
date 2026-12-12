# `apps/receiver-web/src/protocol/` — Wire Protocol (TypeScript)

## Purpose & Boundaries
Mirror of `crates/mdas-protocol`. Owns binary big-endian packet parsing/packing and JSON control message TypeScript types.

## Inventory
- `types.ts` — Constants, `BinaryMsgType`, `AudioStreamConfig`, `ClientControlMsg`, `ServerControlMsg`.
- `binary.ts` — `DataView`-based parser for `AudioFrame` (`0x01`, 20-byte header) and `TimeSyncResp` (`0x03`, 32 bytes), and encoder for `TimeSyncReq` (`0x02`, 16 bytes).
- `binary.test.ts` — Unit tests for valid packets, truncated buffers, and malformed headers.

## Invariants
- Zero browser DOM or WebSocket dependencies.
- All multi-byte integers are Big-Endian (`false` littleEndian flag in `DataView`).
- Validate `payloadLen` and exact total buffer length before slicing.

## Verification
- `npx vitest run src/protocol/binary.test.ts`
