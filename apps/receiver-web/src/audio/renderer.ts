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
  private groupDelaySec = 0.2;
  private jitterMs = 10;
  private manualCalSec = 0.0;
  private lastEffectiveLeadMs = 200;

  private initialized = false;
  private nextPlayTimeCtx = 0;
  private consecutiveLateDrops = 0;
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
    this.groupDelaySec = Math.min(0.6, Math.max(0.06, delayMs / 1000));
  }

  public setJitterMs(jitterMs: number): void {
    this.jitterMs = Math.max(0, jitterMs);
  }

  public setManualCalibrationMs(calMs: number): void {
    this.manualCalSec = Math.min(0.3, Math.max(-0.3, calMs / 1000));
  }

  public flush(): void {
    this.initialized = false;
    this.nextPlayTimeCtx = 0;
    this.consecutiveLateDrops = 0;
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
    const ctx = this.ensureContext();
    if (ctx.state !== 'running' || !this.gainNode || !this.timeSync.isSynced()) {
      return;
    }

    if (discontinuity) {
      this.flush();
    }

    const numChannels = Math.min(2, channelData.length);
    const numSamples = channelData[0]?.length ?? 0;
    if (numChannels === 0 || numSamples === 0) return;

    const frameDurSec = numSamples / sampleRate;
    const nowCtx = ctx.currentTime;

    const effectiveLeadSec = computeAutoPlayoutLeadSec(
      this.groupDelaySec,
      this.getReportedOutputLatencySec(),
      this.jitterMs,
      this.manualCalSec,
    );
    this.lastEffectiveLeadMs = effectiveLeadSec * 1000;
    let idealPlayCtx = this.hostTsUsToCtxSec(ctx, hostTsUs) + effectiveLeadSec;

    // If frames arrive late, drop up to 4 stale packets, then force-reanchor so audio
    // can never get permanently stuck dropping every incoming packet.
    if (idealPlayCtx + frameDurSec < nowCtx + 0.005) {
      this.consecutiveLateDrops++;
      if (this.initialized && this.consecutiveLateDrops < 5) {
        this.droppedLateFrames++;
        return;
      }
      idealPlayCtx = nowCtx + effectiveLeadSec;
      this.nextPlayTimeCtx = idealPlayCtx;
      this.consecutiveLateDrops = 0;
    } else {
      this.consecutiveLateDrops = 0;
    }

    if (!this.initialized || this.nextPlayTimeCtx < nowCtx) {
      this.nextPlayTimeCtx = Math.max(idealPlayCtx, nowCtx + 0.035);
      this.initialized = true;
    }

    const syncErrorSec = this.nextPlayTimeCtx - idealPlayCtx;
    const step = this.drift.step(syncErrorSec, frameDurSec);
    this.lastSyncErrorMs = syncErrorSec * 1000;
    this.lastPlaybackRate = step.playbackRate;

    if (step.hardResync) {
      this.nextPlayTimeCtx = Math.max(idealPlayCtx, nowCtx + 0.02);
      this.hardResyncCount++;
    }

    let framePeak = 0;
    const audioBuffer = ctx.createBuffer(numChannels, numSamples, sampleRate);
    for (let ch = 0; ch < numChannels; ch++) {
      const samples = channelData[ch];
      for (let i = 0; i < samples.length; i += 8) {
        const a = Math.abs(samples[i]);
        if (a > framePeak) framePeak = a;
      }
      if (step.hardResync || discontinuity) {
        applyMicroFadeIn(samples, 240);
      }
      audioBuffer.getChannelData(ch).set(samples);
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
    this.scheduledFrames++;

    this.nextPlayTimeCtx += frameDurSec / step.playbackRate;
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
