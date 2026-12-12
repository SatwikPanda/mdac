export interface TimeSyncSample {
  rttUs: number;
  offsetUs: number;
}

const WINDOW_SIZE = 21;

export class TimeSyncEngine {
  private readonly samples: TimeSyncSample[] = [];
  private writeIndex = 0;
  private synced = false;
  private totalSamples = 0;
  private offsetUs = 0;
  private lastRttUs = 0;
  private jitterMs = 0;

  public reset(): void {
    this.samples.length = 0;
    this.writeIndex = 0;
    this.synced = false;
    this.totalSamples = 0;
    this.offsetUs = 0;
    this.lastRttUs = 0;
    this.jitterMs = 0;
  }

  public ingestResponse(t1Us: number, t2Us: number, t3Us: number, t4Us: number): void {
    const rttUs = Math.max(0, t4Us - t1Us - (t3Us - t2Us));
    // host_time_us ≈ client_perf_us + theta
    const thetaUs = (t2Us - t1Us + (t3Us - t4Us)) / 2;

    if (this.samples.length > 0) {
      const deltaMs = Math.abs(rttUs - this.lastRttUs) / 1000;
      this.jitterMs = this.jitterMs * 0.8 + deltaMs * 0.2;
    }
    this.lastRttUs = rttUs;

    const sample: TimeSyncSample = { rttUs, offsetUs: thetaUs };
    if (this.samples.length < WINDOW_SIZE) {
      this.samples.push(sample);
    } else {
      this.samples[this.writeIndex] = sample;
      this.writeIndex = (this.writeIndex + 1) % WINDOW_SIZE;
    }

    // Min-RTT quartile (lowest 25%, at least 1 sample) + median filter
    const sortedByRtt = [...this.samples].sort((a, b) => a.rttUs - b.rttUs);
    const keepCount = Math.max(1, Math.floor(sortedByRtt.length / 4));
    const bestQuartile = sortedByRtt.slice(0, keepCount).sort((a, b) => a.offsetUs - b.offsetUs);
    const mid = Math.floor(bestQuartile.length / 2);
    const medianThetaUs =
      bestQuartile.length % 2 === 1
        ? bestQuartile[mid].offsetUs
        : (bestQuartile[mid - 1].offsetUs + bestQuartile[mid].offsetUs) / 2;

    this.totalSamples++;
    if (!this.synced) {
      this.offsetUs = medianThetaUs;
      this.synced = true;
    } else if (this.totalSamples <= 10) {
      // Fast initial convergence during first sync burst
      this.offsetUs = this.offsetUs * 0.85 + medianThetaUs * 0.15;
    } else {
      const delta = medianThetaUs - this.offsetUs;
      if (Math.abs(delta) > 250_000) {
        this.offsetUs += delta * 0.15;
      } else {
        this.offsetUs += Math.max(-8_000, Math.min(8_000, delta * 0.05));
      }
    }
  }

  public isSynced(): boolean {
    return this.synced;
  }

  public getOffsetUs(): number {
    return this.offsetUs;
  }

  public getLastRttMs(): number {
    return this.lastRttUs / 1000;
  }

  public getJitterMs(): number {
    return this.jitterMs;
  }

  public hostTsUsToClientPerfMs(hostTsUs: number): number {
    return (hostTsUs - this.offsetUs) / 1000;
  }
}
