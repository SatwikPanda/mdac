import { OpusDecoderWebWorker } from 'opus-decoder';

export interface DecodedPcmFrame {
  channelData: Float32Array[];
  samplesDecoded: number;
  sampleRate: number;
}

export class WorkerOpusDecoder {
  private readonly worker: OpusDecoderWebWorker<48000>;
  private readyPromise: Promise<void>;
  private disposed = false;

  constructor() {
    this.worker = new OpusDecoderWebWorker({
      forceStereo: true,
      sampleRate: 48000,
    });
    this.readyPromise = this.worker.ready;
  }

  public async waitReady(): Promise<void> {
    await this.readyPromise;
  }

  public async reset(): Promise<void> {
    if (this.disposed) return;
    await this.readyPromise;
    await this.worker.reset();
  }

  public async decodeFrame(opusPayload: Uint8Array): Promise<DecodedPcmFrame | null> {
    if (this.disposed) return null;
    await this.readyPromise;
    const result = await this.worker.decodeFrame(opusPayload);
    if (result.samplesDecoded <= 0 || result.channelData.length === 0) {
      return null;
    }
    return {
      channelData: result.channelData,
      samplesDecoded: result.samplesDecoded,
      sampleRate: result.sampleRate,
    };
  }

  public async dispose(): Promise<void> {
    if (this.disposed) return;
    this.disposed = true;
    try {
      await this.worker.free();
    } catch {
      // Ignore cleanup errors on already-terminated worker
    }
  }
}
