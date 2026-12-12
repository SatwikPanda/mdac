import {
  DriftController,
  applyMicroFadeIn,
  computeAutoPlayoutLeadSec,
} from '../sync/driftController';
import { TimeSyncEngine } from '../sync/timeSync';

export interface RendererStats {
  bufferMs: number;
  syncErrorMs: number;
  reportedOutputLatencyMs: number;
  osLatencyAvailable: boolean;
  groupDelayMs: number;
  effectiveLeadMs: number;
  decodedPeak: number;
  scheduledFrames: number;
  droppedLateFrames: number;
  hardResyncCount: number;
  playbackRate: number;
  audioContextState: AudioContextState;
  isSecureContext: boolean;
}

export interface AudioRenderer {
  unlockFromUserGesture(): Promise<void>;
  schedulePcm(
    channelData: Float32Array[],
    sampleRate: number,
    hostTsUs: number,
    discontinuity: boolean,
  ): void;
  setVolume(volume01: number): void;
  setMuted(muted: boolean): void;
  setGroupDelayMs(delayMs: number): void;
  setJitterMs(jitterMs: number): void;
  setManualCalibrationMs(calMs: number): void;
  flush(): void;
  getStats(): RendererStats;
  dispose(): Promise<void>;
}

interface LegacyAudioWindow extends Window {
  webkitAudioContext?: typeof AudioContext;
}

export class LookAheadBufferRenderer implements AudioRenderer {
  private ctx: AudioContext | null = null;
  private gainNode: GainNode | null = null;
  private readonly drift = new DriftController();
  private readonly timeSync: TimeSyncEngine;

  private volume01 = 1.0;
  private muted = false;
  private groupDelaySec = 0.22;
  private jitterMs = 10;
  private manualCalSec = 0.0;
  private lastEffectiveLeadMs = 220;
  private smoothedLeadSec: number | null = null;

  private pendingChunks: Float32Array[][] = [];
  private pendingSamples = 0;
  private pendingSampleRate = 48000;
  private pendingFirstHostTsUs = 0;

  private initialized = false;
  private nextPlayTimeCtx = 0;
  private scheduledFrames = 0;
  private droppedLateFrames = 0;
  private hardResyncCount = 0;
  private lastSyncErrorMs = 0;
  private lastPlaybackRate = 1.0;
  private lastPeak = 0;

  constructor(timeSync: TimeSyncEngine) {
    this.timeSync = timeSync;
  }

  private ensureContext(): AudioContext {
    if (!this.ctx) {
      const w = window as LegacyAudioWindow;
      const Ctor = window.AudioContext ?? w.webkitAudioContext;
      if (!Ctor) {
        throw new Error('Web Audio API is not supported in this browser.');
      }
      this.ctx = new Ctor({ sampleRate: 48000, latencyHint: 'interactive' });
      this.gainNode = this.ctx.createGain();
      this.applyGain();
      this.gainNode.connect(this.ctx.destination);
    }
    return this.ctx;
  }

  public async unlockFromUserGesture(): Promise<void> {
    const ctx = this.ensureContext();
    if (ctx.state === 'suspended') {
      await ctx.resume();
    }
  }

  public setVolume(volume01: number): void {
    this.volume01 = Math.min(1, Math.max(0, volume01));
    this.applyGain();
  }

  public setMuted(muted: boolean): void {
    this.muted = muted;
    this.applyGain();
  }

  public setGroupDelayMs(delayMs: number): void {
    this.groupDelaySec = Math.min(0.7, Math.max(0.12, delayMs / 1000));
  }

  public setJitterMs(jitterMs: number): void {
    this.jitterMs = Math.max(0, jitterMs);
  }

  public setManualCalibrationMs(calMs: number): void {
    this.manualCalSec = Math.min(0.3, Math.max(-0.3, calMs / 1000));
  }

  private clearPending(): void {
    this.pendingChunks.length = 0;
    this.pendingSamples = 0;
    this.pendingFirstHostTsUs = 0;
  }

  public flush(): void {
    this.initialized = false;
    this.nextPlayTimeCtx = 0;
    this.smoothedLeadSec = null;
    this.clearPending();
    this.drift.reset();
  }

  private applyGain(): void {
    if (!this.ctx || !this.gainNode) return;
    const target = this.muted ? 0 : this.volume01;
    this.gainNode.gain.setTargetAtTime(target, this.ctx.currentTime, 0.015);
  }

  private hasOsOutputLatency(): boolean {
    return (
      this.ctx !== null &&
      typeof this.ctx.outputLatency === 'number' &&
      this.ctx.outputLatency > 0.005
    );
  }

  private getReportedOutputLatencySec(): number {
    if (!this.ctx) return 0;
    const out = typeof this.ctx.outputLatency === 'number' ? this.ctx.outputLatency : 0;
    const base = typeof this.ctx.baseLatency === 'number' ? this.ctx.baseLatency : 0;
    return out > 0 ? out : base;
  }

  private hostTsUsToCtxSec(ctx: AudioContext, hostTsUs: number): number {
    // Anchor directly against (performance.now(), ctx.currentTime) so Android Chrome
    // AAudio/OpenSL getOutputTimestamp() driver lag never corrupts scheduling.
    const targetPerfMs = this.timeSync.hostTsUsToClientPerfMs(hostTsUs);
    return ctx.currentTime + (targetPerfMs - performance.now()) / 1000;
  }

  public schedulePcm(
    channelData: Float32Array[],
    sampleRate: number,
    hostTsUs: number,
    discontinuity: boolean,
  ): void {
    void discontinuity;
    const ctx = this.ensureContext();
    if (ctx.state !== 'running' || !this.gainNode || !this.timeSync.isSynced()) {
      return;
    }

    const numChannels = Math.min(2, channelData.length);
    const numSamples = channelData[0]?.length ?? 0;
    if (numChannels === 0 || numSamples === 0) return;

    if (this.pendingSamples > 0 && sampleRate !== this.pendingSampleRate) {
      this.clearPending();
    }
    if (this.pendingSamples === 0) {
      this.pendingSampleRate = sampleRate;
      this.pendingFirstHostTsUs = hostTsUs;
    }

    this.pendingChunks.push(channelData.slice(0, numChannels));
    this.pendingSamples += numSamples;

    const targetBatchSamples = Math.round(sampleRate * 0.04);
    const bufferAheadSec = this.initialized ? this.nextPlayTimeCtx - ctx.currentTime : 0;
    if (this.pendingSamples >= targetBatchSamples || (this.initialized && bufferAheadSec < 0.08)) {
      this.emitCoalescedBlock(ctx);
    }
  }

  private emitCoalescedBlock(ctx: AudioContext): void {
    if (!this.gainNode || this.pendingChunks.length === 0 || this.pendingSamples === 0) {
      return;
    }

    const chunks = this.pendingChunks.splice(0, this.pendingChunks.length);
    const totalSamples = this.pendingSamples;
    const sampleRate = this.pendingSampleRate;
    const blockHostTsUs = this.pendingFirstHostTsUs;
    this.clearPending();

    const numChannels = Math.min(2, chunks[0]?.length ?? 0);
    if (numChannels === 0) return;

    const blockDurSec = totalSamples / sampleRate;
    const nowCtx = ctx.currentTime;

    const targetLeadSec = computeAutoPlayoutLeadSec(
      this.groupDelaySec,
      this.getReportedOutputLatencySec(),
      this.jitterMs,
      this.manualCalSec,
    );
    if (this.smoothedLeadSec === null) {
      this.smoothedLeadSec = targetLeadSec;
    } else {
      const maxSlew = Math.max(0.002, 0.002 * (blockDurSec / 0.02));
      const delta = targetLeadSec - this.smoothedLeadSec;
      this.smoothedLeadSec += Math.min(maxSlew, Math.max(-maxSlew, delta));
    }
    const leadSec = this.smoothedLeadSec;
    this.lastEffectiveLeadMs = leadSec * 1000;
    const idealPlayCtx = this.hostTsUsToCtxSec(ctx, blockHostTsUs) + leadSec;

    let needsFadeIn = false;
    let fadeSamples = 144;

    if (!this.initialized) {
      this.nextPlayTimeCtx = Math.max(idealPlayCtx, nowCtx + Math.min(0.14, leadSec));
      this.initialized = true;
      needsFadeIn = true;
      fadeSamples = 144;
    } else if (this.nextPlayTimeCtx < nowCtx + 0.004) {
      this.nextPlayTimeCtx = Math.max(idealPlayCtx, nowCtx + Math.min(0.12, leadSec));
      this.hardResyncCount++;
      this.drift.reset();
      needsFadeIn = true;
      fadeSamples = 192;
    }

    const syncErrorSec = this.nextPlayTimeCtx - idealPlayCtx;
    const step = this.drift.step(syncErrorSec, blockDurSec);
    this.lastSyncErrorMs = syncErrorSec * 1000;
    this.lastPlaybackRate = step.playbackRate;

    if (step.hardResync) {
      if (syncErrorSec > 0) {
        this.droppedLateFrames++;
        return;
      }
      this.nextPlayTimeCtx = Math.max(idealPlayCtx, nowCtx + 0.06);
      this.hardResyncCount++;
      needsFadeIn = true;
      fadeSamples = 192;
    }

    let framePeak = 0;
    const audioBuffer = ctx.createBuffer(numChannels, totalSamples, sampleRate);
    for (let ch = 0; ch < numChannels; ch++) {
      const dest = audioBuffer.getChannelData(ch);
      let writePos = 0;
      for (const chunk of chunks) {
        const samples = chunk[ch] ?? chunk[0];
        if (!samples) continue;
        for (let i = 0; i < samples.length; i += 8) {
          const a = Math.abs(samples[i]);
          if (a > framePeak) framePeak = a;
        }
        dest.set(samples, writePos);
        writePos += samples.length;
      }
      if (needsFadeIn) {
        applyMicroFadeIn(dest, fadeSamples);
      }
    }
    this.lastPeak = this.lastPeak * 0.5 + framePeak * 0.5;

    const source = ctx.createBufferSource();
    source.buffer = audioBuffer;
    source.playbackRate.value = step.playbackRate;
    source.connect(this.gainNode);
    source.onended = () => {
      try {
        source.disconnect();
      } catch {
        // Ignore already-disconnected source
      }
    };
    source.start(this.nextPlayTimeCtx);
    this.scheduledFrames += chunks.length;

    this.nextPlayTimeCtx += blockDurSec / step.playbackRate;
  }

  public getStats(): RendererStats {
    const bufferMs =
      this.ctx && this.initialized ? Math.max(0, (this.nextPlayTimeCtx - this.ctx.currentTime) * 1000) : 0;
    return {
      bufferMs,
      syncErrorMs: this.lastSyncErrorMs,
      reportedOutputLatencyMs: this.getReportedOutputLatencySec() * 1000,
      osLatencyAvailable: this.hasOsOutputLatency(),
      groupDelayMs: this.groupDelaySec * 1000,
      effectiveLeadMs: this.lastEffectiveLeadMs,
      decodedPeak: this.lastPeak,
      scheduledFrames: this.scheduledFrames,
      droppedLateFrames: this.droppedLateFrames,
      hardResyncCount: this.hardResyncCount,
      playbackRate: this.lastPlaybackRate,
      audioContextState: this.ctx?.state ?? 'suspended',
      isSecureContext: window.isSecureContext,
    };
  }

  public async dispose(): Promise<void> {
    this.flush();
    if (this.ctx) {
      try {
        await this.ctx.close();
      } catch {
        // Ignore close errors
      }
      this.ctx = null;
      this.gainNode = null;
    }
  }
}
