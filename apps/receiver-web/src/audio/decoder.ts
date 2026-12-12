import OpusWorker from './opus.worker?worker';

export interface DecodedPcmFrame {
  channelData: Float32Array[];
  samplesDecoded: number;
  sampleRate: number;
}

type WorkerReply =
  | { id: number; ok: true; kind: 'ready' | 'reset' | 'freed' }
  | {
      id: number;
      ok: true;
      kind: 'decoded';
      channelData: Float32Array[];
      samplesDecoded: number;
      sampleRate: number;
    }
  | { id: number; ok: false; error: string };

interface PendingReq {
  resolve: (value: WorkerReply) => void;
  reject: (err: Error) => void;
}

export class WorkerOpusDecoder {
  private readonly worker: Worker;
  private readonly pending = new Map<number, PendingReq>();
  private nextId = 1;
  private readyPromise: Promise<void>;
  private disposed = false;
  private decodeErrorCount = 0;
  private lastError: string | null = null;

  constructor() {
    this.worker = new OpusWorker();
    this.worker.onmessage = (ev: MessageEvent<WorkerReply>) => {
      const msg = ev.data;
      const entry = this.pending.get(msg.id);
      if (!entry) return;
      this.pending.delete(msg.id);
      if (msg.ok) {
        entry.resolve(msg);
      } else {
        this.decodeErrorCount++;
        this.lastError = msg.error;
        entry.reject(new Error(msg.error));
      }
    };
    this.worker.onerror = (ev: ErrorEvent) => {
      this.decodeErrorCount++;
      this.lastError = ev.message || 'Opus worker crashed';
      for (const [, entry] of this.pending) {
        entry.reject(new Error(this.lastError));
      }
      this.pending.clear();
    };
    this.readyPromise = this.request({ type: 'init' }).then(() => undefined);
  }

  private request(
    payload:
      | { type: 'init' }
      | { type: 'reset' }
      | { type: 'free' }
      | { type: 'decode'; payload: ArrayBuffer },
    transfer?: Transferable[],
  ): Promise<WorkerReply> {
    if (this.disposed) {
      return Promise.reject(new Error('Decoder disposed'));
    }
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      if (transfer && transfer.length > 0) {
        this.worker.postMessage({ id, ...payload }, transfer);
      } else {
        this.worker.postMessage({ id, ...payload });
      }
    });
  }

  public async waitReady(): Promise<void> {
    await this.readyPromise;
  }

  public async reset(): Promise<void> {
    if (this.disposed) return;
    await this.readyPromise;
    await this.request({ type: 'reset' });
  }

  public async decodeFrame(opusPayload: Uint8Array): Promise<DecodedPcmFrame | null> {
    if (this.disposed) return null;
    await this.readyPromise;
    const copy = new Uint8Array(opusPayload.byteLength);
    copy.set(opusPayload);
    const reply = await this.request(
      { type: 'decode', payload: copy.buffer },
      [copy.buffer],
    );
    if (reply.ok && reply.kind === 'decoded') {
      if (reply.samplesDecoded <= 0 || reply.channelData.length === 0) {
        return null;
      }
      return {
        channelData: reply.channelData,
        samplesDecoded: reply.samplesDecoded,
        sampleRate: reply.sampleRate,
      };
    }
    return null;
  }

  public getErrorCount(): number {
    return this.decodeErrorCount;
  }

  public getLastError(): string | null {
    return this.lastError;
  }

  public async dispose(): Promise<void> {
    if (this.disposed) return;
    try {
      await this.request({ type: 'free' });
    } catch {
      // Ignore worker shutdown errors
    } finally {
      this.disposed = true;
      this.pending.clear();
      this.worker.terminate();
    }
  }
}
