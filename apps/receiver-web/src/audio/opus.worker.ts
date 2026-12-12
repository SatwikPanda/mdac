import { OpusDecoder } from 'opus-decoder';

type WorkerRequest =
  | { id: number; type: 'init' }
  | { id: number; type: 'reset' }
  | { id: number; type: 'free' }
  | { id: number; type: 'decode'; payload: ArrayBuffer };

type WorkerResponse =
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

let decoder: OpusDecoder<48000> | null = null;
let readyPromise: Promise<void> | null = null;

async function ensureDecoder(): Promise<OpusDecoder<48000>> {
  if (!decoder) {
    decoder = new OpusDecoder({
      forceStereo: true,
      sampleRate: 48000,
    });
    readyPromise = decoder.ready;
  }
  if (readyPromise) {
    await readyPromise;
  }
  return decoder;
}

self.onmessage = async (event: MessageEvent<WorkerRequest>) => {
  const msg = event.data;
  try {
    if (msg.type === 'init') {
      await ensureDecoder();
      const reply: WorkerResponse = { id: msg.id, ok: true, kind: 'ready' };
      self.postMessage(reply);
      return;
    }

    if (msg.type === 'reset') {
      if (decoder) {
        await decoder.reset();
      }
      const reply: WorkerResponse = { id: msg.id, ok: true, kind: 'reset' };
      self.postMessage(reply);
      return;
    }

    if (msg.type === 'free') {
      if (decoder) {
        decoder.free();
        decoder = null;
        readyPromise = null;
      }
      const reply: WorkerResponse = { id: msg.id, ok: true, kind: 'freed' };
      self.postMessage(reply);
      return;
    }

    if (msg.type === 'decode') {
      const dec = await ensureDecoder();
      const res = dec.decodeFrame(new Uint8Array(msg.payload));
      const transfers: ArrayBuffer[] = [];
      const clonedChannels: Float32Array[] = res.channelData.map((ch) => {
        const copy = new Float32Array(ch.length);
        copy.set(ch);
        transfers.push(copy.buffer);
        return copy;
      });
      const reply: WorkerResponse = {
        id: msg.id,
        ok: true,
        kind: 'decoded',
        channelData: clonedChannels,
        samplesDecoded: res.samplesDecoded,
        sampleRate: res.sampleRate,
      };
      self.postMessage(reply, { transfer: transfers });
    }
  } catch (err) {
    const reply: WorkerResponse = {
      id: msg.id,
      ok: false,
      error: err instanceof Error ? err.message : String(err),
    };
    self.postMessage(reply);
  }
};
