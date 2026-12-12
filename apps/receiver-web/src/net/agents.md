# `apps/receiver-web/src/net/` — Receiver WebSocket Client & Recovery

## Purpose & Boundaries
Manages same-origin WebSocket connectivity, URL `#` fragment token extraction, automatic exponential-backoff reconnect, `visibilitychange` foreground recovery, and SNTP/metrics scheduling.

## Inventory
- `wsClient.ts` — `ReceiverWsClient` class handling `JOIN`, binary audio dispatch, binary SNTP pings, and reconnect lifecycle.

## Invariants
- Parse `#s=...&t=...` from `window.location.hash` and immediately clear via `history.replaceState`.
- Derive `ws://` vs `wss://` dynamically from `window.location.protocol`.
- Stop auto-reconnect immediately on fatal server errors (`E1001`, `E1005`, `E1006`).

## Verification
- `npx tsc --noEmit`
