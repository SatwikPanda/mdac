import { describe, expect, it } from 'vitest';
import {
  DriftController,
  MAX_CATCHUP_RATE_DELTA,
  MAX_RATE_DELTA,
  MIN_BUFFER_FLOOR_SEC,
  applyMicroFadeIn,
  computeAutoPlayoutLeadSec,
} from './driftController';

describe('DriftController', () => {
  it('holds 1.0 within ±8ms deadband', () => {
    const dc = new DriftController();
    const res = dc.step(0.006, 0.02);
    expect(res.hardResync).toBe(false);
    expect(res.playbackRate).toBe(1.0);
  });

  it('clamps PI soft-lock playbackRate within ±0.5% for moderate error and ±1.5% for catch-up', () => {
    const dc = new DriftController();
    const late = dc.step(0.035, 0.02);
    expect(late.hardResync).toBe(false);
    expect(late.playbackRate).toBeGreaterThan(1.0);
    expect(late.playbackRate).toBeLessThanOrEqual(1.0 + MAX_RATE_DELTA);

    const early = dc.step(-0.035, 0.02);
    expect(early.hardResync).toBe(false);
    expect(early.playbackRate).toBeLessThan(1.0);
    expect(early.playbackRate).toBeGreaterThanOrEqual(1.0 - MAX_RATE_DELTA);

    const catchup = dc.step(0.09, 0.04);
    expect(catchup.hardResync).toBe(false);
    expect(catchup.playbackRate).toBeGreaterThan(1.0 + MAX_RATE_DELTA);
    expect(catchup.playbackRate).toBeLessThanOrEqual(1.0 + MAX_CATCHUP_RATE_DELTA);
  });

  it('triggers hard resync only when error reaches 200ms', () => {
    const dc = new DriftController();
    const below = dc.step(0.15, 0.04);
    expect(below.hardResync).toBe(false);

    const res = dc.step(0.21, 0.04);
    expect(res.hardResync).toBe(true);
    expect(res.playbackRate).toBe(1.0);
  });

  it('applies linear fade-in envelope cleanly', () => {
    const buf = new Float32Array([1, 1, 1, 1]);
    applyMicroFadeIn(buf, 4);
    expect(buf[0]).toBe(0);
    expect(buf[1]).toBeCloseTo(0.25);
    expect(buf[3]).toBeCloseTo(0.75);
  });

  it('computes automatic playout lead with 120ms jitter floor even when BT outputLatency exceeds groupDelay', () => {
    expect(computeAutoPlayoutLeadSec(0.15, 0.28, 0, 0)).toBeCloseTo(MIN_BUFFER_FLOOR_SEC);
    expect(computeAutoPlayoutLeadSec(0.15, 0.28, 20, 0)).toBeCloseTo(0.16);
    expect(computeAutoPlayoutLeadSec(0.42, 0.22, 10, 0)).toBeCloseTo(0.2);
  });
});
