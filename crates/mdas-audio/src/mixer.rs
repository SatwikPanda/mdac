/// Downmixes/upmixes arbitrary interleaved PCM channels into 2.0 interleaved stereo f32.
pub fn mix_to_stereo_f32(input: &[f32], channels: u16, out: &mut Vec<f32>) {
    out.clear();
    let ch = usize::from(channels);
    if ch == 0 || input.is_empty() {
        return;
    }

    let frames = input.len() / ch;
    out.reserve(frames * 2);

    match ch {
        1 => {
            for &m in &input[..frames] {
                out.push(m);
                out.push(m);
            }
        }
        2 => {
            out.extend_from_slice(&input[..frames * 2]);
        }
        _ => {
            // Standard ITU-R BS.775 fold-down using FL/FR + Center + Surrounds when present
            for frame in input[..frames * ch].chunks_exact(ch) {
                let fl = frame[0];
                let fr = frame[1];
                let fc = if ch >= 3 { frame[2] * 0.7071 } else { 0.0 };
                // Index 3 is typically LFE; attenuate or omit LFE to avoid clipping
                let sl = if ch >= 5 { frame[4] * 0.5 } else { 0.0 };
                let sr = if ch >= 6 { frame[5] * 0.5 } else { 0.0 };
                out.push((fl + fc + sl).clamp(-1.0, 1.0));
                out.push((fr + fc + sr).clamp(-1.0, 1.0));
            }
        }
    }
}

/// Resamples interleaved stereo f32 from `src_rate` to `dst_rate` using linear interpolation.
pub fn resample_stereo_linear(
    stereo_in: &[f32],
    src_rate: u32,
    dst_rate: u32,
    out: &mut Vec<f32>,
) {
    out.clear();
    if stereo_in.len() < 2 || src_rate == 0 || dst_rate == 0 {
        return;
    }
    if src_rate == dst_rate {
        out.extend_from_slice(stereo_in);
        return;
    }

    let in_frames = stereo_in.len() / 2;
    let ratio = f64::from(src_rate) / f64::from(dst_rate);
    let out_frames = ((in_frames as f64) / ratio).round().max(1.0) as usize;
    out.reserve(out_frames * 2);

    for i in 0..out_frames {
        let src_pos = (i as f64) * ratio;
        let idx0 = (src_pos.floor() as usize).min(in_frames - 1);
        let idx1 = (idx0 + 1).min(in_frames - 1);
        let frac = (src_pos - (idx0 as f64)) as f32;

        let l0 = stereo_in[idx0 * 2];
        let r0 = stereo_in[idx0 * 2 + 1];
        let l1 = stereo_in[idx1 * 2];
        let r1 = stereo_in[idx1 * 2 + 1];

        out.push(l0 + (l1 - l0) * frac);
        out.push(r0 + (r1 - r0) * frac);
    }
}

pub fn compute_peak_abs(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0f32, |acc, &s| acc.max(s.abs()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downmix_mono_and_surround_to_stereo() {
        let mut out = Vec::new();
        mix_to_stereo_f32(&[0.5, -0.25], 1, &mut out);
        assert_eq!(out, vec![0.5, 0.5, -0.25, -0.25]);

        mix_to_stereo_f32(&[0.2, 0.4, 0.0, 0.0, 0.2, 0.2], 6, &mut out);
        assert_eq!(out.len(), 2);
        assert!((out[0] - 0.3).abs() < 1e-5);
        assert!((out[1] - 0.5).abs() < 1e-5);
    }

    #[test]
    fn linear_resampler_preserves_duration_ratio() {
        // 441 stereo frames @ 44.1kHz = 10ms -> ~480 stereo frames @ 48kHz
        let input: Vec<f32> = (0..441).flat_map(|i| [i as f32 / 441.0, 0.0]).collect();
        let mut out = Vec::new();
        resample_stereo_linear(&input, 44_100, 48_000, &mut out);
        assert_eq!(out.len() / 2, 480);
    }
}
