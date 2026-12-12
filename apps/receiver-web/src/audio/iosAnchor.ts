interface AudioSessionNavigator extends Navigator {
  audioSession?: {
    type: 'auto' | 'playback' | 'transient' | 'transient-solo' | 'ambient' | 'play-and-record';
  };
}

function isIosDevice(): boolean {
  const ua = navigator.userAgent;
  return (
    /iPad|iPhone|iPod/.test(ua) ||
    (navigator.platform === 'MacIntel' && navigator.maxTouchPoints > 1)
  );
}

export class IosBackgroundAnchor {
  private audioEl: HTMLAudioElement | null = null;

  public async startFromUserGesture(onPlay: () => void, onPause: () => void): Promise<void> {
    const nav = navigator as AudioSessionNavigator;
    if (window.isSecureContext && nav.audioSession) {
      try {
        nav.audioSession.type = 'playback';
      } catch {
        // Ignore unsupported audioSession assignment
      }
    }

    // Only use the silent <audio> anchor on iOS/iPadOS where Web Audio gets muted by the
    // hardware silent switch. On Android Chrome, a competing <audio> element is unnecessary.
    if (isIosDevice()) {
      if (!this.audioEl) {
        const el = document.createElement('audio');
        el.src = '/silent.wav';
        el.loop = true;
        el.setAttribute('playsinline', '');
        el.volume = 0.01;
        el.style.display = 'none';
        document.body.appendChild(el);
        this.audioEl = el;
      }

      try {
        await this.audioEl.play();
      } catch {
        // Autoplay fallback may fail if not inside direct gesture; ignore non-fatal
      }
    }

    if ('mediaSession' in navigator) {
      try {
        navigator.mediaSession.metadata = new MediaMetadata({
          title: 'MDAS Live Audio',
          artist: 'Desktop Stream',
          album: 'LAN Audio Broadcast',
        });
        navigator.mediaSession.playbackState = 'playing';
        navigator.mediaSession.setActionHandler('play', () => {
          void this.audioEl?.play();
          navigator.mediaSession.playbackState = 'playing';
          onPlay();
        });
        navigator.mediaSession.setActionHandler('pause', () => {
          navigator.mediaSession.playbackState = 'paused';
          onPause();
        });
      } catch {
        // Some browsers restrict MediaSession action handlers
      }
    }
  }

  public setPlaybackState(playing: boolean): void {
    if ('mediaSession' in navigator) {
      navigator.mediaSession.playbackState = playing ? 'playing' : 'paused';
    }
  }

  public stop(): void {
    if (this.audioEl) {
      this.audioEl.pause();
      this.audioEl.remove();
      this.audioEl = null;
    }
    if ('mediaSession' in navigator) {
      navigator.mediaSession.playbackState = 'none';
    }
  }
}
