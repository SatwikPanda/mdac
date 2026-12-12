import { describe, expect, it } from 'vitest';
import {
  DriftController,
  MAX_RATE_DELTA,
  MIN_BUFFER_FLOOR_SEC,
  applyMicroFadeIn,
  computeEffectiveLeadSec,
} from './driftController';

describe('DriftController', () => {
  it('holds 1.0 within ±2ms deadband', () => {
    const dc = new DriftController();
    const res = dc.step(0.0015, 0.02);
    expect(res.hardResync).toBe(false);
    expect(res.playbackRate).toBe(1.0);
  });

  it('clamps PI soft-lock playbackRate within ±0.5%', () => {
    const dc = new DriftController();
    const late = dc.step(0.035, 0.02);
    expect(late.hardResync).toBe(false);
    expect(late.playbackRate).toBeGreaterThan(1.0);
    expect(late.playbackRate).toBeLessThanOrEqual(1.0 + MAX_RATE_DELTA);

    const early = dc.step(-0.035, 0.02);
    expect(early.hardResync).toBe(false);
    expect(early.playbackRate).toBeLessThan(1.0);
    expect(early.playbackRate).toBeGreaterThanOrEqual(1.0 - MAX_RATE_DELTA);
  });

  it('triggers hard resync when error reaches 40ms', () => {
    const dc = new DriftController();
    const res = dc.step(0.045, 0.02);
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

  it('clamps effective playout lead to >= 80ms even when Bluetooth outputLatency exceeds groupDelay', () => {
    expect(computeEffectiveLeadSec(0.15, 0.28, 0)).toBeCloseTo(MIN_BUFFER_FLOOR_SEC);
    expect(computeEffectiveLeadSec(0.3, 0.2, 0)).toBeCloseTo(0.1);
  });
});
