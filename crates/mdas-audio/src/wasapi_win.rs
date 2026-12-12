use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use wasapi::{
    initialize_mta, DeviceEnumerator, Direction, SampleType, StreamMode, WaveFormat,
};

use crate::traits::{AudioCaptureSource, AudioError, PcmChunk};

pub struct WasapiLoopbackCapture {
    pub device_name_filter: Option<String>,
}

impl Default for WasapiLoopbackCapture {
    fn default() -> Self {
        Self {
            device_name_filter: None,
        }
    }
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
            match run_wasapi_session(&self, &mut producer, &stop_flag, &mut discontinuity) {
                Ok(()) => break,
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

fn run_wasapi_session(
    cfg: &WasapiLoopbackCapture,
    producer: &mut rtrb::Producer<PcmChunk>,
    stop_flag: &Arc<AtomicBool>,
    discontinuity: &mut bool,
) -> Result<(), AudioError> {
    let enumerator = DeviceEnumerator::new()
        .map_err(|e| AudioError::CaptureInit(format!("DeviceEnumerator: {e}")))?;

    let device = if let Some(filter) = &cfg.device_name_filter {
        let col = enumerator
            .get_device_collection(&Direction::Render)
            .map_err(|e| AudioError::CaptureInit(format!("get_device_collection: {e}")))?;
        let mut found = None;
        for dev in &col {
            if let Ok(dev) = dev {
                if let Ok(name) = dev.get_friendlyname() {
                    if name.to_ascii_lowercase().contains(&filter.to_ascii_lowercase()) {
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

    let dev_name = device.get_friendlyname().unwrap_or_else(|_| "Default Output".into());
    tracing::info!("Opening WASAPI loopback on render endpoint: {dev_name}");

    let mut audio_client = device
        .get_iaudioclient()
        .map_err(|e| AudioError::CaptureInit(format!("get_iaudioclient: {e}")))?;

    // Request 48kHz stereo f32 via autoconvert so Windows handles high-quality SRC when possible
    let desired_format = WaveFormat::new(32, 32, &SampleType::Float, 48_000, 2, None);
    let (_def_period, min_period) = audio_client
        .get_device_period()
        .map_err(|e| AudioError::CaptureInit(format!("get_device_period: {e}")))?;

    let stream_mode = StreamMode::EventsShared {
        autoconvert: true,
        buffer_duration_hns: min_period.max(100_000),
    };

    audio_client
        .initialize_client(&desired_format, &Direction::Capture, &stream_mode)
        .map_err(|e| AudioError::CaptureInit(format!("initialize_client: {e}")))?;

    let capture_client = audio_client
        .get_audiocaptureclient()
        .map_err(|e| AudioError::CaptureInit(format!("get_audiocaptureclient: {e}")))?;

    let event_handle = audio_client
        .set_get_eventhandle()
        .map_err(|e| AudioError::CaptureInit(format!("set_get_eventhandle: {e}")))?;

    audio_client
        .start_stream()
        .map_err(|e| AudioError::CaptureInit(format!("start_stream: {e}")))?;

    let block_align = desired_format.get_blockalign() as usize;
    let mut byte_queue: VecDeque<u8> = VecDeque::with_capacity(block_align * 4096);
    let silence_frame_count = 960usize; // 20ms @ 48kHz
    let mut last_packet_at = Instant::now();

    while !stop_flag.load(Ordering::Relaxed) {
        // Wait up to 20ms so silent desktop audio keeps advancing the stream clock
        let _ = event_handle.wait_for_event(20);

        match capture_client.read_from_device_to_deque(&mut byte_queue) {
            Ok(_buf_info) => {
                if !byte_queue.is_empty() {
                    last_packet_at = Instant::now();
                    let available_bytes = byte_queue.len();
                    let complete_bytes = (available_bytes / 4) * 4;
                    if complete_bytes > 0 {
                        let mut samples = Vec::with_capacity(complete_bytes / 4);
                        for _ in 0..(complete_bytes / 4) {
                            let b0 = byte_queue.pop_front().unwrap_or(0);
                            let b1 = byte_queue.pop_front().unwrap_or(0);
                            let b2 = byte_queue.pop_front().unwrap_or(0);
                            let b3 = byte_queue.pop_front().unwrap_or(0);
                            samples.push(f32::from_le_bytes([b0, b1, b2, b3]));
                        }
                        let chunk = PcmChunk {
                            samples,
                            sample_rate_hz: 48_000,
                            channels: 2,
                            discontinuity: *discontinuity,
                            is_silence: false,
                        };
                        *discontinuity = false;
                        let _ = producer.push(chunk);
                    }
                } else if last_packet_at.elapsed() >= Duration::from_millis(20) {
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
            Err(e) => {
                let msg = format!("{e}");
                if msg.contains("0x88890004") || msg.to_ascii_lowercase().contains("invalidated") {
                    let _ = audio_client.stop_stream();
                    return Err(AudioError::DeviceInvalidated);
                }
                let _ = audio_client.stop_stream();
                return Err(AudioError::CaptureInit(msg));
            }
        }
    }

    let _ = audio_client.stop_stream();
    Ok(())
}
