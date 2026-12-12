import { describe, expect, it } from 'vitest';
import { TimeSyncEngine } from './timeSync';

describe('TimeSyncEngine', () => {
  it('converges accurately and rejects asymmetric downlink Wi-Fi spikes', () => {
    const engine = new TimeSyncEngine();
    const trueOffsetUs = 500_000; // host clock is 500ms ahead of client

    // Feed 10 clean symmetric pings (RTT = 4ms)
    for (let i = 0; i < 10; i++) {
      const t1 = i * 50_000;
      const t2 = t1 + trueOffsetUs + 2_000;
      const t3 = t2 + 100;
      const t4 = t1 + 4_100;
      engine.ingestResponse(t1, t2, t3, t4);
    }

    expect(engine.isSynced()).toBe(true);
    expect(Math.abs(engine.getOffsetUs() - trueOffsetUs)).toBeLessThan(1_000);

    // Inject 4 asymmetric downlink spikes (+150ms on t4)
    for (let i = 10; i < 14; i++) {
      const t1 = i * 50_000;
      const t2 = t1 + trueOffsetUs + 2_000;
      const t3 = t2 + 100;
      const t4 = t1 + 154_100;
      engine.ingestResponse(t1, t2, t3, t4);
    }

    // Min-RTT quartile filter ignores the 154ms spikes cleanly
    expect(Math.abs(engine.getOffsetUs() - trueOffsetUs)).toBeLessThan(2_000);
  });
});
