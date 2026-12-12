export const DEADBAND_SEC = 0.008;
export const HARD_RESYNC_SEC = 0.2;
export const MAX_RATE_DELTA = 0.005;
export const MAX_CATCHUP_RATE_DELTA = 0.015;
export const MIN_BUFFER_FLOOR_SEC = 0.12;
const KP = 0.25;
const KI = 0.05;

export function computeAutoPlayoutLeadSec(
  groupDelaySec: number,
  reportedOutputLatencySec: number,
  jitterMs: number,
  fineTuneSec: number,
): number {
  const jitterFloor =
    MIN_BUFFER_FLOOR_SEC + Math.min(0.1, Math.max(0, jitterMs / 1000) * 2.0);
  return Math.max(
    jitterFloor,
    groupDelaySec - reportedOutputLatencySec - fineTuneSec,
  );
}

export interface DriftStepResult {
  playbackRate: number;
  hardResync: boolean;
  syncErrorSec: number;
}

function clamp(val: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, val));
}

export class DriftController {
  private integralError = 0;

  public reset(): void {
    this.integralError = 0;
  }

  /**
   * syncErrorSec = scheduledPlayCtx - idealPlayCtx
   * Positive means playback is late relative to ideal timeline (speed up > 1.0).
   */
  public step(syncErrorSec: number, frameDurationSec: number): DriftStepResult {
    if (Math.abs(syncErrorSec) >= HARD_RESYNC_SEC) {
      this.integralError = 0;
      return {
        playbackRate: 1.0,
        hardResync: true,
        syncErrorSec,
      };
    }

    if (Math.abs(syncErrorSec) <= DEADBAND_SEC) {
      this.integralError *= 0.95;
      return {
        playbackRate: 1.0,
        hardResync: false,
        syncErrorSec,
      };
    }

    this.integralError = clamp(this.integralError + syncErrorSec * frameDurationSec, -0.05, 0.05);
    const correction = KP * syncErrorSec + KI * this.integralError;
    const limit = Math.abs(syncErrorSec) > 0.045 ? MAX_CATCHUP_RATE_DELTA : MAX_RATE_DELTA;
    const playbackRate = clamp(1.0 + correction, 1.0 - limit, 1.0 + limit);

    return {
      playbackRate,
      hardResync: false,
      syncErrorSec,
    };
  }
}

export function applyMicroFadeIn(channel: Float32Array, fadeSamples = 240): void {
  const count = Math.min(fadeSamples, channel.length);
  for (let i = 0; i < count; i++) {
    channel[i] *= i / count;
  }
}
