use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wasapi::{
    initialize_mta, AudioClient, DeviceEnumerator, Direction, SampleType, StreamMode, WaveFormat,
};

use crate::traits::{AudioCaptureSource, AudioError, PcmChunk};

pub struct WasapiLoopbackCapture {
    pub selected_device: Arc<Mutex<Option<String>>>,
    pub reopen_flag: Arc<AtomicBool>,
    pub active_device_out: Arc<Mutex<String>>,
}

impl Default for WasapiLoopbackCapture {
    fn default() -> Self {
        Self {
            selected_device: Arc::new(Mutex::new(None)),
            reopen_flag: Arc::new(AtomicBool::new(false)),
            active_device_out: Arc::new(Mutex::new("All System Audio (Auto)".into())),
        }
    }
}

pub fn list_render_devices() -> Vec<String> {
    // Run COM MTA enumeration on a disposable worker thread so we never pollute
    // an STA GUI main thread (e.g., Tauri's OleInitialize).
    std::thread::spawn(|| {
        let _ = initialize_mta();
        let Ok(enumerator) = DeviceEnumerator::new() else {
            return Vec::new();
        };
        let Ok(col) = enumerator.get_device_collection(&Direction::Render) else {
            return Vec::new();
        };
        let mut names = Vec::new();
        for dev in &col {
            if let Ok(dev) = dev {
                if let Ok(name) = dev.get_friendlyname() {
                    if !name.is_empty() && !names.contains(&name) {
                        names.push(name);
                    }
                }
            }
        }
        names
    })
    .join()
    .unwrap_or_default()
}

impl AudioCaptureSource for WasapiLoopbackCapture {
    fn run(
        self: Box<Self>,
        mut producer: rtrb::Producer<PcmChunk>,
        stop_flag: Arc<AtomicBool>,
    ) -> Result<(), AudioError> {
        initialize_mta()
            .ok()
            .map_err(|hr| AudioError::CaptureInit(format!("COM MTA init failed: {hr:?}")))?;

        let mut discontinuity = false;
        while !stop_flag.load(Ordering::Relaxed) {
            self.reopen_flag.store(false, Ordering::Relaxed);
            match run_wasapi_session(&self, &mut producer, &stop_flag, &mut discontinuity) {
                Ok(()) => {
                    if self.reopen_flag.load(Ordering::Relaxed) && !stop_flag.load(Ordering::Relaxed)
                    {
                        discontinuity = true;
                        continue;
                    }
                    break;
                }
                Err(AudioError::DeviceInvalidated) => {
                    tracing::warn!("WASAPI device invalidated; reinitializing loopback");
                    discontinuity = true;
                    std::thread::sleep(Duration::from_millis(250));
                }
                Err(e) => {
                    tracing::error!("WASAPI session error: {e}; retrying in 500ms");
                    discontinuity = true;
                    std::thread::sleep(Duration::from_millis(500));
                }
            }
        }
        Ok(())
    }
}

fn open_loopback_client(
    filter: Option<&str>,
) -> Result<(AudioClient, WaveFormat, String, Option<wasapi::Handle>), AudioError> {
    // When Auto (no specific render endpoint chosen), prefer Windows 10/11 Process Loopback
    // excluding only our own PID. This captures all system audio directly from the Windows
    // software mixer regardless of virtual 7.1 surround APOs or output switching.
    if filter.is_none() {
        let own_pid = std::process::id();
        let desired_fmt = WaveFormat::new(32, 32, &SampleType::Float, 48_000, 2, None);
        if let Ok(mut client) = AudioClient::new_application_loopback_client(own_pid, false) {
            let events_mode = StreamMode::EventsShared {
                autoconvert: true,
                buffer_duration_hns: 2_000_000,
            };
            if client
                .initialize_client(&desired_fmt, &Direction::Capture, &events_mode)
                .is_ok()
            {
                if let Ok(event_handle) = client.set_get_eventhandle() {
                    let label = "All System Audio (Windows Process Loopback)".to_string();
                    tracing::info!(
                        "Opening WASAPI Process Loopback (EventsShared, 200ms buffer, excluding PID {own_pid}): 48000 Hz, 2 ch, 32-bit Float"
                    );
                    return Ok((client, desired_fmt, label, Some(event_handle)));
                }
            }
        }

        match AudioClient::new_application_loopback_client(own_pid, false) {
            Ok(mut client) => {
                let mode = StreamMode::PollingShared {
                    autoconvert: true,
                    buffer_duration_hns: 2_000_000,
                };
                if client
                    .initialize_client(&desired_fmt, &Direction::Capture, &mode)
                    .is_ok()
                {
                    let label = "All System Audio (Windows Process Loopback)".to_string();
                    tracing::info!(
                        "Opening WASAPI Process Loopback (PollingShared, 200ms buffer, excluding PID {own_pid}): 48000 Hz, 2 ch, 32-bit Float"
                    );
                    return Ok((client, desired_fmt, label, None));
                }
            }
            Err(e) => {
                tracing::warn!(
                    "Process loopback unavailable ({e}); falling back to default render endpoint"
                );
            }
        }
    }

    let enumerator = DeviceEnumerator::new()
        .map_err(|e| AudioError::CaptureInit(format!("DeviceEnumerator: {e}")))?;

    let device = if let Some(filter_name) = filter {
        let col = enumerator
            .get_device_collection(&Direction::Render)
            .map_err(|e| AudioError::CaptureInit(format!("get_device_collection: {e}")))?;
        let mut found = None;
        for dev in &col {
            if let Ok(dev) = dev {
                if let Ok(name) = dev.get_friendlyname() {
                    if name == filter_name
                        || name
                            .to_ascii_lowercase()
                            .contains(&filter_name.to_ascii_lowercase())
                    {
                        found = Some(dev);
                        break;
                    }
                }
            }
        }
        match found {
            Some(d) => d,
            None => enumerator
                .get_default_device(&Direction::Render)
                .map_err(|e| AudioError::CaptureInit(format!("get_default_device: {e}")))?,
        }
    } else {
        enumerator
            .get_default_device(&Direction::Render)
            .map_err(|e| AudioError::CaptureInit(format!("get_default_device: {e}")))?
    };

    let dev_name = device
        .get_friendlyname()
        .unwrap_or_else(|_| "Default Output".into());

    let mut audio_client = device
        .get_iaudioclient()
        .map_err(|e| AudioError::CaptureInit(format!("get_iaudioclient: {e}")))?;

    let mix_format = audio_client
        .get_mixformat()
        .map_err(|e| AudioError::CaptureInit(format!("get_mixformat: {e}")))?;

    let channels = mix_format.get_nchannels();
    let sample_rate = mix_format.get_samplespersec();
    let bits_per_sample = mix_format.get_bitspersample();
    let valid_bits = mix_format.get_validbitspersample();
    let subformat = mix_format.get_subformat().unwrap_or(SampleType::Float);

    tracing::info!(
        "Opening WASAPI endpoint loopback on '{dev_name}': {sample_rate} Hz, {channels} ch, {bits_per_sample}-bit (valid {valid_bits}) {subformat}"
    );

    let stream_mode = StreamMode::PollingShared {
        autoconvert: false,
        buffer_duration_hns: 2_000_000,
    };

    audio_client
        .initialize_client(&mix_format, &Direction::Capture, &stream_mode)
        .map_err(|e| AudioError::CaptureInit(format!("initialize_client: {e}")))?;

    Ok((audio_client, mix_format, dev_name, None))
}

fn run_wasapi_session(
    cfg: &WasapiLoopbackCapture,
    producer: &mut rtrb::Producer<PcmChunk>,
    stop_flag: &Arc<AtomicBool>,
    discontinuity: &mut bool,
) -> Result<(), AudioError> {
    let filter = cfg
        .selected_device
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();

    let (audio_client, mix_format, dev_name, event_handle) =
        open_loopback_client(filter.as_deref())?;
    {
        let mut g = cfg
            .active_device_out
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *g = dev_name;
    }

    let channels = mix_format.get_nchannels();
    let sample_rate = mix_format.get_samplespersec();
    let bits_per_sample = mix_format.get_bitspersample();
    let block_align = mix_format.get_blockalign() as usize;
    let subformat = mix_format.get_subformat().unwrap_or(SampleType::Float);

    let capture_client = audio_client
        .get_audiocaptureclient()
        .map_err(|e| AudioError::CaptureInit(format!("get_audiocaptureclient: {e}")))?;

    audio_client
        .start_stream()
        .map_err(|e| AudioError::CaptureInit(format!("start_stream: {e}")))?;

    let mut byte_queue: VecDeque<u8> = VecDeque::with_capacity(block_align.max(4) * 4096);
    let silence_frame_count = 960usize; // 20ms @ 48kHz
    let mut last_packet_at = Instant::now();
    let mut idle_silence_mode = false;

    while !stop_flag.load(Ordering::Relaxed) && !cfg.reopen_flag.load(Ordering::Relaxed) {
        let mut drained_any = false;

        loop {
            match capture_client.get_next_packet_size() {
                Ok(Some(0)) | Ok(None) => break,
                Ok(Some(_frames)) => {
                    match capture_client.read_from_device_to_deque(&mut byte_queue) {
                        Ok(buf_info) => {
                            drained_any = true;
                            idle_silence_mode = false;
                            last_packet_at = Instant::now();
                            if buf_info.flags.data_discontinuity {
                                tracing::debug!("WASAPI transient data_discontinuity flag observed");
                            }
                            let samples = decode_deque_samples(
                                &mut byte_queue,
                                &mix_format,
                                subformat,
                                bits_per_sample,
                                buf_info.flags.silent,
                            );
                            if !samples.is_empty() {
                                let chunk = PcmChunk {
                                    samples,
                                    sample_rate_hz: sample_rate,
                                    channels,
                                    discontinuity: *discontinuity,
                                    is_silence: buf_info.flags.silent,
                                };
                                *discontinuity = false;
                                let _ = producer.push(chunk);
                            }
                        }
                        Err(e) => {
                            let msg = format!("{e}");
                            let _ = audio_client.stop_stream();
                            if msg.contains("0x88890004")
                                || msg.to_ascii_lowercase().contains("invalidated")
                            {
                                return Err(AudioError::DeviceInvalidated);
                            }
                            return Err(AudioError::CaptureInit(msg));
                        }
                    }
                }
                Err(e) => {
                    let msg = format!("{e}");
                    let _ = audio_client.stop_stream();
                    if msg.contains("0x88890004")
                        || msg.to_ascii_lowercase().contains("invalidated")
                    {
                        return Err(AudioError::DeviceInvalidated);
                    }
                    return Err(AudioError::CaptureInit(msg));
                }
            }
        }

        if !drained_any {
            if !idle_silence_mode && last_packet_at.elapsed() >= Duration::from_millis(80) {
                idle_silence_mode = true;
            }
            if idle_silence_mode && last_packet_at.elapsed() >= Duration::from_millis(20) {
                last_packet_at = Instant::now();
                let chunk = PcmChunk {
                    samples: vec![0.0f32; silence_frame_count * 2],
                    sample_rate_hz: 48_000,
                    channels: 2,
                    discontinuity: *discontinuity,
                    is_silence: true,
                };
                *discontinuity = false;
                let _ = producer.push(chunk);
            }
        }

        if let Some(ref h_event) = event_handle {
            let _ = h_event.wait_for_event(25);
        } else {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    let _ = audio_client.stop_stream();
    Ok(())
}

fn decode_deque_samples(
    queue: &mut VecDeque<u8>,
    mix_format: &WaveFormat,
    subformat: SampleType,
    bits_per_sample: u16,
    is_silent_flag: bool,
) -> Vec<f32> {
    let bytes_per_sample = usize::from(bits_per_sample / 8).max(1);
    let block_align = (mix_format.get_blockalign() as usize).max(bytes_per_sample);
    let complete_bytes = (queue.len() / block_align) * block_align;
    if complete_bytes == 0 {
        return Vec::new();
    }

    let sample_count = complete_bytes / bytes_per_sample;
    let mut out = Vec::with_capacity(sample_count);

    match (subformat, bits_per_sample) {
        (SampleType::Float, 32) => {
            for _ in 0..sample_count {
                let b0 = queue.pop_front().unwrap_or(0);
                let b1 = queue.pop_front().unwrap_or(0);
                let b2 = queue.pop_front().unwrap_or(0);
                let b3 = queue.pop_front().unwrap_or(0);
                out.push(if is_silent_flag {
                    0.0
                } else {
                    f32::from_le_bytes([b0, b1, b2, b3])
                });
            }
        }
        (SampleType::Int, 16) => {
            for _ in 0..sample_count {
                let b0 = queue.pop_front().unwrap_or(0);
                let b1 = queue.pop_front().unwrap_or(0);
                let s = i16::from_le_bytes([b0, b1]);
                out.push(if is_silent_flag {
                    0.0
                } else {
                    f32::from(s) / 32768.0
                });
            }
        }
        (SampleType::Int, 32) => {
            for _ in 0..sample_count {
                let b0 = queue.pop_front().unwrap_or(0);
                let b1 = queue.pop_front().unwrap_or(0);
                let b2 = queue.pop_front().unwrap_or(0);
                let b3 = queue.pop_front().unwrap_or(0);
                let s = i32::from_le_bytes([b0, b1, b2, b3]);
                out.push(if is_silent_flag {
                    0.0
                } else {
                    (s as f32) / 2147483648.0
                });
            }
        }
        (SampleType::Int, 24) => {
            for _ in 0..sample_count {
                let b0 = queue.pop_front().unwrap_or(0);
                let b1 = queue.pop_front().unwrap_or(0);
                let b2 = queue.pop_front().unwrap_or(0);
                let sign = if (b2 & 0x80) != 0 { 0xff } else { 0x00 };
                let s = i32::from_le_bytes([b0, b1, b2, sign]);
                out.push(if is_silent_flag {
                    0.0
                } else {
                    (s as f32) / 8388608.0
                });
            }
        }
        _ => {
            for _ in 0..complete_bytes {
                let _ = queue.pop_front();
            }
        }
    }

    out
}
