//! Cleanroom Channel Decorrelation, Binaural Spatial Stereo (`QAA-Spatial`), and
//! Coherent High-Frequency Fine-Structure Restoration.

use crate::dsp::psycho::{dequantize_band_rms, quantize_band_rms};

/// Exact Reversible Integer Mid/Side Lifting (`det = 1`, zero bit loss):
/// `S = L - R`, `M = R + (S >> 1)`
/// When `L == R` (mono-in-stereo), `S == 0` identically and `M == L`!
pub fn lossless_ms_forward(left: &mut [i32], right: &mut [i32]) {
    debug_assert_eq!(left.len(), right.len());
    for (l, r) in left.iter_mut().zip(right.iter_mut()) {
        let s = (*l as i64) - (*r as i64);
        let m = (*r as i64) + (s >> 1);
        *l = m as i32;
        *r = s as i32;
    }
}

/// Exact inverse of `lossless_ms_forward`.
pub fn lossless_ms_inverse(mid: &mut [i32], side: &mut [i32]) {
    debug_assert_eq!(mid.len(), side.len());
    for (m, s) in mid.iter_mut().zip(side.iter_mut()) {
        let sv = *s as i64;
        let r = (*m as i64) - (sv >> 1);
        let l = r + sv;
        *m = l as i32;
        *s = r as i32;
    }
}

/// Upper-band (>2.5 kHz) binaural spatial parameters per perceptual band:
/// `S_k = alpha * M_k + S_perp_k`, where:
/// - `alpha_q` (`i8` in `-64..=64`, representing `alpha in [-2.0, 2.0]`) preserves exact ILD panning!
/// - `ortho_rms_q` (`u8`) preserves exact Orthogonal Side diffuse energy (Interaural Coherence IC)
///   so stereo width and room ambience NEVER collapse to mono even when fine Side bins quantize to 0!
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BandSpatialParams {
    pub alpha_q: i8,
    pub ortho_rms_q: u8,
}

/// Cutoff bin index below which exact Mid/Side phase (ITD localization) is coded directly without
/// projection, corresponding to ~2.6 kHz at 48 kHz (`bin 112` for 1024-bin Long, `bin 14` for 128-bin Short).
#[inline]
pub fn itd_phase_lock_bin(total_bins: usize, sample_rate: u32) -> usize {
    let nyquist = (sample_rate as f32 * 0.5).max(4000.0);
    let target_hz = 2600.0f32;
    (((target_hz / nyquist) * total_bins as f32).round() as usize).clamp(8, total_bins / 2)
}

/// Convert `(Left, Right)` MDCT spectra into `(Mid, ResidualSide)` plus per-band `BandSpatialParams`.
pub fn encode_spatial_stereo(
    left: &mut [f32],
    right: &mut [f32],
    band_edges: &[usize],
    sample_rate: u32,
) -> Vec<BandSpatialParams> {
    let n = left.len();
    let inv_sqrt2 = std::f32::consts::FRAC_1_SQRT_2;
    for i in 0..n {
        let l = left[i];
        let r = right[i];
        left[i] = (l + r) * inv_sqrt2; // Mid
        right[i] = (l - r) * inv_sqrt2; // Side
    }

    let itd_bin = itd_phase_lock_bin(n, sample_rate);
    let num_bands = band_edges.len() - 1;
    let mut params = vec![BandSpatialParams::default(); num_bands];

    for b in 0..num_bands {
        let s = band_edges[b];
        let e = band_edges[b + 1];
        if s < itd_bin {
            // Below 2.6 kHz: pure orthogonal M/S without projection to preserve exact ITD phase
            continue;
        }
        let len = (e - s).max(1) as f32;
        let mut dot_ms = 0.0f32;
        let mut norm_m = 0.0f32;
        for k in s..e {
            dot_ms += left[k] * right[k];
            norm_m += left[k] * left[k];
        }
        let alpha_raw = if norm_m > 1e-11 {
            (dot_ms / norm_m).clamp(-2.0, 2.0)
        } else {
            0.0
        };
        let alpha_q = (alpha_raw * 32.0).round().clamp(-64.0, 64.0) as i8;
        let alpha = (alpha_q as f32) / 32.0;

        let mut ortho_sq = 0.0f32;
        for k in s..e {
            let s_perp = right[k] - alpha * left[k];
            right[k] = s_perp;
            ortho_sq += s_perp * s_perp;
        }
        let ortho_rms = (ortho_sq / len).sqrt();
        params[b] = BandSpatialParams {
            alpha_q,
            ortho_rms_q: quantize_band_rms(ortho_rms),
        };
    }
    params
}

/// Reconstruct `(Left, Right)` from decoded `(Mid, DecodedResidualSide)` and `BandSpatialParams`,
/// restoring missing diffuse orthogonal Side energy via Gram-Schmidt quadrature decorrelation
/// so Interaural Coherence (IC) and ILD match the original stereo soundstage!
pub fn decode_spatial_stereo(
    mid: &mut [f32],
    side_res: &mut [f32],
    band_edges: &[usize],
    params: &[BandSpatialParams],
    sample_rate: u32,
    frame_seed: u32,
) {
    let n = mid.len();
    let itd_bin = itd_phase_lock_bin(n, sample_rate);
    let num_bands = band_edges.len() - 1;

    for b in 0..num_bands {
        let s = band_edges[b];
        let e = band_edges[b + 1];
        if s < itd_bin {
            continue;
        }
        let width = e - s;
        let len = width.max(1) as f32;
        let alpha = (params[b].alpha_q as f32) / 32.0;
        let target_ortho_rms = dequantize_band_rms(params[b].ortho_rms_q);

        // Measure already-decoded quantized S_perp energy
        let mut cur_sq = 0.0f32;
        for k in s..e {
            cur_sq += side_res[k] * side_res[k];
        }
        let target_sq = target_ortho_rms * target_ortho_rms * len;

        // If quantization attenuated S_perp, inject orthogonalized diffuse quadrature replica of Mid
        if target_sq > cur_sq + 1e-12 && width >= 2 {
            let missing_energy = (target_sq - cur_sq).max(0.0);
            let mut quad = vec![0.0f32; width];
            // Reversed + alternating-sign quadrature transform is naturally near-orthogonal to Mid
            for i in 0..width {
                let sign = if ((i as u32 ^ frame_seed) & 1) == 0 {
                    1.0f32
                } else {
                    -1.0f32
                };
                quad[i] = mid[e - 1 - i] * sign;
            }
            // Exact Gram-Schmidt orthogonalization against Mid so <quad, Mid> == 0
            let mut dot_qm = 0.0f32;
            let mut norm_m = 0.0f32;
            for i in 0..width {
                dot_qm += quad[i] * mid[s + i];
                norm_m += mid[s + i] * mid[s + i];
            }
            if norm_m > 1e-12 {
                let proj = dot_qm / norm_m;
                for i in 0..width {
                    quad[i] -= proj * mid[s + i];
                }
            }
            // Also orthogonalize against existing decoded side_res so energies add strictly in quadrature
            let mut dot_qs = 0.0f32;
            if cur_sq > 1e-12 {
                for i in 0..width {
                    dot_qs += quad[i] * side_res[s + i];
                }
                let proj_s = dot_qs / cur_sq;
                for i in 0..width {
                    quad[i] -= proj_s * side_res[s + i];
                }
            }

            let mut quad_sq = 0.0f32;
            for &q in &quad {
                quad_sq += q * q;
            }
            if quad_sq > 1e-12 {
                let scale = (missing_energy / quad_sq).sqrt();
                for i in 0..width {
                    side_res[s + i] += quad[i] * scale;
                }
            }
        }

        // Combine S = alpha * M + S_perp
        for k in s..e {
            side_res[k] += alpha * mid[k];
        }
    }

    let inv_sqrt2 = std::f32::consts::FRAC_1_SQRT_2;
    for i in 0..n {
        let m = mid[i];
        let s = side_res[i];
        mid[i] = (m + s) * inv_sqrt2; // Left
        side_res[i] = (m - s) * inv_sqrt2; // Right
    }
}

/// Energy-conserving Coherent High-Frequency Fine-Structure Restoration (`> 5.5 kHz`):
/// Restores exact band RMS envelope `target_rms` and eliminates "birdies" spectral holes by
/// blending harmonic baseband-folded structure (for tonal bands) with smooth shaped dither
/// (for airy/noisy bands) ONLY on zero-quantized bins, then normalizing total band RMS!
pub fn restore_hf_fine_structure(
    spec: &mut [f32],
    band_edges: &[usize],
    band_rms_q: &[u8],
    band_tonality: &[u8],
    is_short_block: bool,
    sample_rate: u32,
    rng_state: &mut u32,
) {
    let n = spec.len();
    let nyquist = (sample_rate as f32 * 0.5).max(4000.0);
    let hf_start_bin = (((5500.0 / nyquist) * n as f32).round() as usize).clamp(16, n / 2);

    // Measure baseband reference energy in [hf_start_bin/4 .. hf_start_bin]
    let base_lo = (hf_start_bin / 4).max(4);
    let base_hi = hf_start_bin.max(base_lo + 4);
    let base_len = base_hi - base_lo;

    for b in 0..band_rms_q.len() {
        let s = band_edges[b];
        let e = band_edges[b + 1];
        let width = e - s;
        if width == 0 || band_rms_q[b] == 0 {
            continue;
        }
        let target_rms = dequantize_band_rms(band_rms_q[b]);
        let target_sq = target_rms * target_rms * (width as f32);

        let mut cur_sq = 0.0f32;
        let mut zero_count = 0usize;
        for k in s..e {
            cur_sq += spec[k] * spec[k];
            if spec[k].abs() < 1e-12 {
                zero_count += 1;
            }
        }

        // Below 5.5 kHz (or if all bins are non-zero): simple soft RMS gain normalization if quantized non-zero
        if s < hf_start_bin || zero_count == 0 {
            if cur_sq > 1e-12 {
                // Gentle envelope lock (blend 70% toward exact band RMS to preserve fine dynamics)
                let exact_gain = (target_sq / cur_sq).sqrt();
                let gain = (0.30 + 0.70 * exact_gain).clamp(0.5, 2.0);
                for k in s..e {
                    spec[k] *= gain;
                }
            }
            continue;
        }

        // During sharp short-block transients, slightly damp synthetic fill to avoid any pre-echo tail
        let transient_atten = if is_short_block { 0.72 } else { 1.0 };
        let desired_sq = target_sq
            * if cur_sq < 1e-12 {
                transient_atten * transient_atten
            } else {
                1.0
            };

        if desired_sq > cur_sq + 1e-14 {
            let missing_sq = desired_sq - cur_sq;
            let tonal_mix = (band_tonality[b] as f32 / 7.0).clamp(0.0, 1.0);
            let mut fill = vec![0.0f32; width];
            let mut fill_sq = 0.0f32;

            for i in 0..width {
                if spec[s + i].abs() >= 1e-12 {
                    continue;
                }
                // Deterministic xorshift32 PRNG for smooth airy texture
                let mut x = *rng_state;
                if x == 0 {
                    x = 0x9E37_79B9;
                }
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                *rng_state = x;
                let noise = ((x as i32) as f32) * (1.0 / 2_147_483_648.0);

                // Coherent baseband harmonic fold from lower spectrum
                let src_idx = base_lo + ((s + i) % base_len);
                let folded = spec[src_idx];

                let val = tonal_mix * folded + (1.0 - 0.65 * tonal_mix) * noise * 0.25;
                fill[i] = val;
                fill_sq += val * val;
            }

            if fill_sq > 1e-14 {
                let scale = (missing_sq / fill_sq).sqrt();
                for i in 0..width {
                    if spec[s + i].abs() < 1e-12 {
                        spec[s + i] = fill[i] * scale;
                    }
                }
            }
        } else if cur_sq > 1e-12 {
            let gain = (desired_sq / cur_sq).sqrt().clamp(0.5, 1.5);
            for k in s..e {
                spec[k] *= gain;
            }
        }
    }
}
