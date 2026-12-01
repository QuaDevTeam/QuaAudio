//! Cleanroom Analytical Bark/ERB Critical-Band Psychoacoustic Model & Transient Detector.
//! Covers full Nyquist bandwidth (0 Hz to fs/2) with explicit high-frequency air preservation.

use crate::dsp::transform::WindowShape;
use crate::format::{FRAME_SAMPLES, SHORT_SAMPLES};

/// Number of perceptual critical bands for Long (1024-bin) frames.
pub const NUM_BANDS: usize = 32;
/// Number of perceptual bands per Short (128-bin) sub-block.
pub const NUM_SHORT_BANDS: usize = 16;

/// Partition 1024 MDCT bins into 32 perceptual Bark/ERB-spaced bands spanning `0..1024` (full Nyquist).
/// Fine 4..8-bin resolution at low/mid frequencies, smooth logarithmic widening in HF up to bin 1024.
pub const LONG_BAND_EDGES: [usize; NUM_BANDS + 1] = [
    0, 4, 8, 12, 16, 20, 24, 30, 36, 44, 52, 62, 74, 88, 104, 122, 144, 168, 196, 228, 264, 304,
    348, 396, 448, 504, 568, 640, 720, 808, 908, 966, 1024,
];

/// Partition 128 short-block MDCT bins into 16 perceptual bands spanning `0..128`.
pub const SHORT_BAND_EDGES: [usize; NUM_SHORT_BANDS + 1] = [
    0, 2, 4, 6, 8, 12, 16, 22, 28, 36, 46, 58, 72, 88, 106, 117, 128,
];

/// Analytical Zwicker/Traunmüller critical band rate `z(f)` in Bark.
#[inline]
pub fn freq_to_bark(freq_hz: f32) -> f32 {
    let f = freq_hz.max(20.0);
    (26.81 * f / (1960.0 + f) - 0.53).clamp(0.0, 26.5)
}

/// Analytical Terhardt (1979) Absolute Threshold of Hearing (dB), modified with QuaAudio's
/// High-Frequency Air Preservation clamp above 10 kHz so crisp overtones, sibilants, and
/// cymbal shimmer are never prematurely discarded like MP3's sfb21 cutoff.
#[inline]
pub fn perceptual_hearing_weight_db(freq_hz: f32) -> f32 {
    let fk = (freq_hz.max(30.0) * 0.001).min(24.0);
    let terhardt =
        3.64 * fk.powf(-0.8) - 6.5 * (-0.6 * (fk - 3.3).powi(2)).exp() + 1e-3 * fk.powi(4);
    // Cap ultrasonic climb so 10-20 kHz air retains high perceptual priority, only relaxing gently >20.5 kHz
    if fk <= 18.5 {
        terhardt.clamp(-6.0, 14.0)
    } else {
        terhardt.clamp(-6.0, 26.0)
    }
}

/// Detect sharp temporal attacks inside the lookahead half (`[1024..2048]`) of a 2048-sample window.
/// High-pass filters adjacent sample differences so drum hits, consonant plosives, and UI clicks
/// trigger short blocks to prevent pre-echo.
pub fn detect_transient_in_lookahead(pcm_2048: &[f32]) -> bool {
    let lookahead = &pcm_2048[FRAME_SAMPLES - SHORT_SAMPLES..2 * FRAME_SAMPLES];
    let sub_len = SHORT_SAMPLES;
    let num_subs = lookahead.len() / sub_len; // 9 sub-segments of 128 samples

    let mut energies = [0.0f32; 9];
    for (s, slot) in energies.iter_mut().enumerate().take(num_subs) {
        let seg = &lookahead[s * sub_len..(s + 1) * sub_len];
        let mut hp_energy = 1e-9f32;
        for i in 1..seg.len() {
            let diff = seg[i] - 0.92 * seg[i - 1];
            hp_energy += diff * diff;
        }
        *slot = hp_energy;
    }

    let mut running_avg = energies[0];
    for &e in &energies[1..num_subs] {
        // Trigger transient short-block switch on a >9.5x sudden high-frequency attack
        // with non-trivial absolute amplitude
        if e > 9.5 * running_avg && e > 1e-4 * (sub_len as f32) {
            return true;
        }
        running_avg = 0.65 * running_avg + 0.35 * e;
    }
    false
}

/// Plan TDAC-valid `WindowShape` sequence across all frames of a cluster/track.
pub fn plan_window_shapes(frame_count: usize, wants_short: &[bool]) -> Vec<WindowShape> {
    let mut shapes = vec![WindowShape::Long; frame_count];
    let mut in_short = false;
    for i in 0..frame_count {
        let next_short = if i + 1 < frame_count {
            wants_short[i + 1]
        } else {
            false
        };
        let curr_short = wants_short[i];

        if !in_short {
            if curr_short {
                // First frame itself has attack
                shapes[i] = WindowShape::ShortEight;
                in_short = true;
            } else if next_short {
                shapes[i] = WindowShape::LongToShort;
                in_short = true;
            } else {
                shapes[i] = WindowShape::Long;
            }
        } else if curr_short || next_short {
            shapes[i] = WindowShape::ShortEight;
            in_short = true;
        } else {
            shapes[i] = WindowShape::ShortToLong;
            in_short = false;
        }
    }
    shapes
}

/// Quantize band RMS energy into 0.5 dB logarithmic integer steps (`u8` in `0..=255`).
/// `0` denotes complete silence (`rms < 1e-6`).
#[inline]
pub fn quantize_band_rms(rms: f32) -> u8 {
    if rms <= 1e-6 {
        return 0;
    }
    // Map [-110 dB .. +17 dB] in 0.5 dB increments into 1..=255
    let db = 20.0 * rms.log10();
    let q = ((db + 110.0) * 2.0).round() as i32;
    q.clamp(1, 255) as u8
}

#[inline]
pub fn dequantize_band_rms(q: u8) -> f32 {
    if q == 0 {
        return 0.0;
    }
    let db = (q as f32) * 0.5 - 110.0;
    10.0f32.powf(db * 0.05)
}

/// Compute band tonality `0..=7` from spectral crest & geometric/arithmetic flatness.
/// High tonality (`6..=7`) means pure harmonics requiring tighter SNR & harmonic HF folding;
/// low tonality (`0..=2`) means breath/noise/cymbal wash tolerating smooth perceptual fill.
pub fn compute_band_tonality(bins: &[f32]) -> u8 {
    if bins.is_empty() {
        return 0;
    }
    let n = bins.len() as f32;
    let mut sum_sq = 0.0f32;
    let mut log_sum = 0.0f32;
    let mut peak_sq = 0.0f32;
    for &v in bins {
        let e = v * v + 1e-14;
        sum_sq += e;
        log_sum += e.ln();
        if e > peak_sq {
            peak_sq = e;
        }
    }
    let arith = sum_sq / n;
    if arith <= 1e-12 {
        return 0;
    }
    let geom = (log_sum / n).exp();
    let flatness = (geom / arith).clamp(0.0, 1.0); // 1.0 = white noise, ~0.0 = pure tone
    let crest = (peak_sq / arith).min(16.0) / 16.0;
    let tonality = (0.65 * (1.0 - flatness.sqrt()) + 0.35 * crest).clamp(0.0, 1.0);
    (tonality * 7.0).round() as u8
}

/// Compute simultaneous Bark-scale perceptual masking offset (in dB) per band for VBR bit allocation.
/// Negative values require finer quantization; positive values allow coarser quantization.
pub fn compute_perceptual_step_offsets_db(
    band_edges: &[usize],
    band_rms_q: &[u8],
    band_tonality: &[u8],
    sample_rate: u32,
    total_bins: usize,
) -> Vec<f32> {
    let mut unused_post = vec![-120.0f32; band_rms_q.len()];
    compute_perceptual_step_offsets_temporal_db(
        band_edges,
        band_rms_q,
        band_tonality,
        sample_rate,
        total_bins,
        &mut unused_post,
        120.0,
    )
}

/// Compute combined simultaneous Zwicker spreading + temporal post-masking perceptual offsets (dB).
/// Temporal post-masking raises quantization step during post-attack / post-vowel decay below 10 kHz
/// while leaving 10-24 kHz air completely unmasked to preserve high-frequency detail.
pub fn compute_perceptual_step_offsets_temporal_db(
    band_edges: &[usize],
    band_rms_q: &[u8],
    band_tonality: &[u8],
    sample_rate: u32,
    total_bins: usize,
    post_mask_db: &mut [f32],
    decay_db: f32,
) -> Vec<f32> {
    let num_bands = band_rms_q.len();
    let nyquist = sample_rate as f32 * 0.5;
    let mut centers_freq = Vec::with_capacity(num_bands);
    let mut centers_bark = Vec::with_capacity(num_bands);
    let mut ath_db = Vec::with_capacity(num_bands);
    let mut band_db = Vec::with_capacity(num_bands);

    for b in 0..num_bands {
        let mid_bin = 0.5 * (band_edges[b] + band_edges[b + 1]) as f32;
        let freq = (mid_bin / total_bins as f32) * nyquist;
        centers_freq.push(freq);
        centers_bark.push(freq_to_bark(freq));
        ath_db.push(perceptual_hearing_weight_db(freq));
        band_db.push(if band_rms_q[b] == 0 {
            -120.0
        } else {
            (band_rms_q[b] as f32) * 0.5 - 110.0
        });
    }

    let mut offsets = vec![0.0f32; num_bands];
    for b in 0..num_bands {
        if band_rms_q[b] == 0 {
            offsets[b] = 40.0;
            post_mask_db[b] = (post_mask_db[b] - decay_db).max(-120.0);
            continue;
        }
        // Simultaneous Zwicker spreading from neighboring Bark bands
        let mut masked_level = -120.0f32;
        for m in 0..num_bands {
            if band_rms_q[m] == 0 {
                continue;
            }
            let dz = centers_bark[b] - centers_bark[m];
            let slope = if dz >= 0.0 {
                // Upward masking slope
                -22.0 + 0.15 * (band_db[m] + 60.0).clamp(0.0, 40.0)
            } else {
                // Steep downward masking slope
                27.0
            };
            // Tonal maskers mask ~12dB less effectively than noise maskers
            let masker_drop = 8.0 + (band_tonality[m] as f32) * 1.1;
            let spread = band_db[m] - masker_drop + slope * dz;
            if spread > masked_level {
                masked_level = spread;
            }
        }
        // Temporal post-masking below 10 kHz (10-24 kHz air protected)
        if centers_freq[b] < 10_000.0 {
            let temp_mask = post_mask_db[b] - decay_db - 6.5;
            if temp_mask > masked_level {
                masked_level = temp_mask;
            }
        }
        post_mask_db[b] = (post_mask_db[b] - decay_db).max(band_db[b]);

        // Tonal target bands demand tighter quantization (-4.5 dB extra SNR)
        let tonality_boost = -(band_tonality[b] as f32) * 0.65;
        let smr = (band_db[b] - masked_level).clamp(-10.0, 30.0);
        offsets[b] = 0.35 * ath_db[b] - 0.30 * smr + tonality_boost;
    }
    offsets
}
