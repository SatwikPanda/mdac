import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { WorkerOpusDecoder } from '../audio/decoder';
import { IosBackgroundAnchor } from '../audio/iosAnchor';
import { LookAheadBufferRenderer } from '../audio/renderer';
import {
  ReceiverWsClient,
  extractPairingParamsFromHash,
  fetchPublicSessionInfo,
  type ClientSnapshot,
} from '../net/wsClient';
import { TimeSyncEngine } from '../sync/timeSync';

export function App() {
  const pairing = useMemo(() => extractPairingParamsFromHash(), []);
  const [nickname, setNickname] = useState<string>(() => {
    try {
      return localStorage.getItem('mdas_nickname') || 'Listener';
    } catch {
      return 'Listener';
    }
  });
  const [pin, setPin] = useState('');
  const [pinRequired, setPinRequired] = useState(false);
  const [sessionValid, setSessionValid] = useState(true);
  const [joined, setJoined] = useState(false);
  const [muted, setMuted] = useState(false);
  const [volume, setVolume] = useState(100);
  const [manualCalMs, setManualCalMs] = useState<number>(() => {
    try {
      const saved = localStorage.getItem('mdas_bt_cal_ms');
      return saved ? Number(saved) : 0;
    } catch {
      return 0;
    }
  });
  const [showDiag, setShowDiag] = useState(false);
  const [showManualCal, setShowManualCal] = useState(false);
  const [joinError, setJoinError] = useState<string | null>(null);
  const [snapshot, setSnapshot] = useState<ClientSnapshot | null>(null);

  const timeSyncRef = useRef<TimeSyncEngine | null>(null);
  const decoderRef = useRef<WorkerOpusDecoder | null>(null);
  const rendererRef = useRef<LookAheadBufferRenderer | null>(null);
  const anchorRef = useRef<IosBackgroundAnchor | null>(null);
  const clientRef = useRef<ReceiverWsClient | null>(null);

  useEffect(() => {
    const timeSync = new TimeSyncEngine();
    const decoder = new WorkerOpusDecoder();
    const renderer = new LookAheadBufferRenderer(timeSync);
    const anchor = new IosBackgroundAnchor();
    const client = new ReceiverWsClient(pairing, timeSync, decoder, renderer, (snap) => {
      setSnapshot(snap);
      if (snap.pinRequired) {
        setPinRequired(true);
      }
    });

    timeSyncRef.current = timeSync;
    decoderRef.current = decoder;
    rendererRef.current = renderer;
    anchorRef.current = anchor;
    clientRef.current = client;

    renderer.setManualCalibrationMs(manualCalMs);
    client.setManualCalMs(manualCalMs);
    setSnapshot(client.getSnapshot());

    void fetchPublicSessionInfo(pairing.sessionId).then((info) => {
      if (!info || !info.active) {
        setSessionValid(false);
        return;
      }
      setPinRequired(info.pin_required);
    });

    return () => {
      client.dispose();
      anchor.stop();
      void renderer.dispose();
      void decoder.dispose();
    };
  }, [pairing]);

  const handleJoin = async () => {
    if (!rendererRef.current || !decoderRef.current || !clientRef.current || !anchorRef.current) {
      return;
    }
    setJoinError(null);
    try {
      localStorage.setItem('mdas_nickname', nickname);
    } catch {
      // Ignore storage failure
    }

    // Call unlock synchronously inside user tap before awaiting anything else
    const unlockPromise = rendererRef.current.unlockFromUserGesture();
    const anchorPromise = anchorRef.current.startFromUserGesture(
      () => {
        setMuted(false);
        clientRef.current?.setMuted(false);
      },
      () => {
        setMuted(true);
        clientRef.current?.setMuted(true);
      },
    );

    try {
      await unlockPromise;
      await anchorPromise;
      await decoderRef.current.waitReady();
      setJoined(true);
      clientRef.current.connect(nickname, pin, pinRequired);
    } catch (err) {
      setJoinError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleLeave = () => {
    clientRef.current?.leave();
    anchorRef.current?.stop();
    setJoined(false);
  };

  const handleVolumeChange = (nextVol: number) => {
    setVolume(nextVol);
    rendererRef.current?.setVolume(nextVol / 100);
  };

  const handleToggleMute = () => {
    const next = !muted;
    setMuted(next);
    clientRef.current?.setMuted(next);
    anchorRef.current?.setPlaybackState(!next);
  };

  const handleCalChange = (ms: number) => {
    setManualCalMs(ms);
    clientRef.current?.setManualCalMs(ms);
    try {
      localStorage.setItem('mdas_bt_cal_ms', String(ms));
    } catch {
      // Ignore
    }
  };

  const statusBadgeClass = (() => {
    if (!snapshot) return 'badge-neutral';
    if (snapshot.status === 'playing') return 'badge-good';
    if (snapshot.status === 'syncing' || snapshot.status === 'reconnecting') return 'badge-warn';
    if (snapshot.status === 'error' || snapshot.status === 'ended') return 'badge-err';
    return 'badge-neutral';
  })();

  return (
    <main class="shell">
      <header class="header">
        <div class="brand">MDAS</div>
        <span class={`badge ${statusBadgeClass}`}>
          {snapshot?.status.toUpperCase() ?? 'READY'}
        </span>
      </header>

      {!joined ? (
        <section class="card">
          <h1>Join Audio Session</h1>
          <p class="muted">
            Connect your Bluetooth earphones to your phone normally, then tap Join below.
          </p>

          {!sessionValid && (
            <div class="alert">
              Session not found or expired. Please rescan the QR code on the desktop host.
            </div>
          )}

          {!pairing.sessionId && (
            <div class="alert">
              Missing session token in URL. Scan the QR code from the desktop host to pair.
            </div>
          )}

          {joinError && <div class="alert">{joinError}</div>}

          <label class="field">
            <span>Device Nickname</span>
            <input
              type="text"
              maxLength={24}
              value={nickname}
              onInput={(e) => setNickname((e.target as HTMLInputElement).value)}
              placeholder="e.g. Alex's Phone"
            />
          </label>

          {pinRequired && (
            <label class="field">
              <span>4-Digit Session PIN</span>
              <input
                type="password"
                inputMode="numeric"
                maxLength={8}
                value={pin}
                onInput={(e) => setPin((e.target as HTMLInputElement).value)}
                placeholder="Enter PIN shown on host"
              />
            </label>
          )}

          <button
            class="btn-primary"
            disabled={!pairing.sessionId || !sessionValid}
            onClick={() => void handleJoin()}
          >
            Tap to Join &amp; Listen
          </button>

          <p class="hint">
            Offline Wi-Fi tip: if your phone warns &ldquo;No Internet&rdquo;, tap{' '}
            <strong>Keep Using Wi-Fi</strong> so audio stays on your local network.
          </p>
        </section>
      ) : (
        <section class="card">
          <div class="status-row">
            <div>
              <h2>{nickname}</h2>
              <p class="muted">{snapshot?.statusMessage}</p>
            </div>
            <div class="listeners-pill">{snapshot?.listenerCount ?? 1} listening</div>
          </div>

          {snapshot?.fatalError && <div class="alert">{snapshot.statusMessage}</div>}
          {snapshot?.lastDecoderError && (
            <div class="alert">Decoder error: {snapshot.lastDecoderError}</div>
          )}

          <div class="slider-block">
            <div class="slider-label">
              <span>Incoming Audio Signal</span>
              <span>
                {snapshot
                  ? `${Math.min(100, Math.round(snapshot.rendererStats.decodedPeak * 100))}%`
                  : '0%'}
              </span>
            </div>
            <div class="meter-track">
              <div
                class="meter-fill"
                style={{
                  width: `${snapshot ? Math.min(100, Math.round(snapshot.rendererStats.decodedPeak * 100)) : 0}%`,
                }}
              />
            </div>
          </div>

          <div class="controls-grid">
            <button
              class={muted ? 'btn-secondary' : 'btn-primary'}
              onClick={handleToggleMute}
            >
              {muted ? 'Unmute Audio' : 'Mute Audio'}
            </button>
            <button class="btn-danger" onClick={handleLeave}>
              Leave
            </button>
          </div>

          <label class="slider-block">
            <div class="slider-label">
              <span>Volume</span>
              <span>{muted ? 'Muted' : `${volume}%`}</span>
            </div>
            <input
              type="range"
              min={0}
              max={100}
              value={volume}
              onInput={(e) => handleVolumeChange(Number((e.target as HTMLInputElement).value))}
            />
          </label>

          <div class="auto-sync-box">
            <div class="slider-label">
              <span>Automatic Sync Offset</span>
              <span class="badge badge-good">AUTO</span>
            </div>
            <div class="auto-sync-metrics">
              <div>
                <span class="muted">Detected Audio Latency: </span>
                <strong>
                  {snapshot?.rendererStats.osLatencyAvailable
                    ? `${snapshot.rendererStats.reportedOutputLatencyMs.toFixed(0)} ms`
                    : `${snapshot?.rendererStats.reportedOutputLatencyMs.toFixed(0) ?? '0'} ms (browser default)`}
                </strong>
              </div>
              <div>
                <span class="muted">Group Sync Target: </span>
                <strong>{snapshot?.rendererStats.groupDelayMs.toFixed(0) ?? '200'} ms</strong>
                <span class="muted"> · Active Lead: </span>
                <strong>{snapshot?.rendererStats.effectiveLeadMs.toFixed(0) ?? '200'} ms</strong>
              </div>
            </div>
            <button class="link-btn" onClick={() => setShowManualCal((v) => !v)}>
              {showManualCal
                ? 'Hide Manual Fine-Tune'
                : `Manual Fine-Tune (Optional${manualCalMs !== 0 ? `: ${manualCalMs > 0 ? '+' : ''}${manualCalMs} ms` : ''})`}
            </button>
            {showManualCal && (
              <div class="slider-block" style={{ marginTop: '8px' }}>
                <div class="slider-label">
                  <span>Manual Trim</span>
                  <span>{manualCalMs > 0 ? `+${manualCalMs} ms` : `${manualCalMs} ms`}</span>
                </div>
                <input
                  type="range"
                  min={-250}
                  max={250}
                  step={5}
                  value={manualCalMs}
                  onInput={(e) => handleCalChange(Number((e.target as HTMLInputElement).value))}
                />
                <div class="preset-row">
                  <button class="chip" onClick={() => handleCalChange(0)}>
                    Reset (0ms)
                  </button>
                  <button class="chip" onClick={() => handleCalChange(170)}>
                    iOS AirPods (+170ms)
                  </button>
                </div>
                <p class="hint">
                  Only needed if your browser hides Bluetooth delay (common on iOS Safari).
                </p>
              </div>
            )}
          </div>

          <button class="link-btn" onClick={() => setShowDiag((v) => !v)}>
            {showDiag ? 'Hide Diagnostics' : 'Show Diagnostics'}
          </button>

          {showDiag && snapshot && (
            <dl class="diag-grid">
              <div>
                <dt>RTT / Jitter</dt>
                <dd>
                  {snapshot.rttMs.toFixed(1)} ms / {snapshot.jitterMs.toFixed(1)} ms
                </dd>
              </div>
              <div>
                <dt>Buffer Depth</dt>
                <dd>{snapshot.rendererStats.bufferMs.toFixed(0)} ms</dd>
              </div>
              <div>
                <dt>Sync Error</dt>
                <dd>{snapshot.rendererStats.syncErrorMs.toFixed(1)} ms</dd>
              </div>
              <div>
                <dt>Playback Rate</dt>
                <dd>{snapshot.rendererStats.playbackRate.toFixed(4)}x</dd>
              </div>
              <div>
                <dt>OS Output Latency</dt>
                <dd>{snapshot.rendererStats.reportedOutputLatencyMs.toFixed(0)} ms</dd>
              </div>
              <div>
                <dt>AudioContext</dt>
                <dd>{snapshot.rendererStats.audioContextState}</dd>
              </div>
              <div>
                <dt>Decoded / Scheduled / Late</dt>
                <dd>
                  {snapshot.decodedFrames} / {snapshot.rendererStats.scheduledFrames} /{' '}
                  {snapshot.rendererStats.droppedLateFrames}
                </dd>
              </div>
              <div>
                <dt>Decode Errors</dt>
                <dd>{snapshot.decodeErrors}</dd>
              </div>
            </dl>
          )}
        </section>
      )}
    </main>
  );
}
