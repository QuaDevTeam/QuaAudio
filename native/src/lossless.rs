//! Cleanroom Reversible Spectral Lossless Codec V2 (`CodecMode::Lossless`, default mode).
//!
//! Key compression mechanisms:
//! 1. Exact leading & trailing digital silence trimming (`leading_silent_samples`, `trailing_silent_samples`).
//! 2. Per-cluster blank-cluster & constant-channel skipping, wasted-LSB shift stripping, and
//!    reversible Mid/Side integer lifting (`S = L - R`, `M = R + (S >> 1)`) with 1-bit Side-channel elision.
//! 3. Homogeneous 3-stream demultiplexing (`meta`, `quot`, `micro`) + packed uniform `rem`:
//!    separating headers/bitmaps/masks, Rice quotients, and Base-3/Base-5 tuplets eliminates
//!    cross-syntax pollution inside rANS and Lazy LZ77 solid windows.
//! 4. Exact compressed-size competition across:
//!    - Direct Lapped `IntMDCT` (`CH_MODE_SPECTRAL`)
//!    - Reversible 2-Tap Pre-Emphasized `IntMDCT` (`CH_MODE_PREEMPH_SPECTRAL`)
//!    - Adaptive Order-8 Integer Levinson-Durbin LPC Time-Domain Coder (`CH_MODE_WAVE_DELTA`)
//! 5. Per-band spectral predictors: `Raw`, `Lag-1`, `Lag-2 Phase-Inverted`, Deterministic Pure-Integer
//!    Backward-Adaptive Per-Bin Sinusoidal `AR(2)`, `Scaled Lag-2`, `Forward Band AR(2)`, and
//!    `Pitch-Warped Lag-2` (`prev2[k + delta_k]`), plus All-Zero Residual Elision, Base-3 Quintets,
//!    and Base-5 Triplets.

use std::f64::consts::PI;

use crate::dsp::psycho::{LONG_BAND_EDGES, NUM_BANDS};
use crate::dsp::spatial::{lossless_ms_forward, lossless_ms_inverse};
use crate::dsp::transform::{int_mdct_cluster_forward, int_mdct_cluster_inverse};
use crate::entropy::lz_solid::{solid_compress_multistream, solid_decompress_multistream};
use crate::entropy::rans::{
    optimal_rice_k, pack_base3_quintets, pack_base5_triplets, split_rice_band,
    unpack_base3_quintets, unpack_base5_triplets, unsplit_rice_band,
};
use crate::format::{
    crc32_i32_samples, read_varint, write_varint, zigzag_decode, zigzag_encode, BitReader,
    BitWriter, ClusterEntry, CodecMode, QaaHeader, QuaAudioError, SamplePrecision,
    DEFAULT_CLUSTER_FRAMES, FORMAT_VERSION, FRAME_SAMPLES, SHORT_BLOCKS_PER_FRAME, SHORT_SAMPLES,
};

const CLUSTER_FLAG_ALL_ZERO: u32 = 0x01;
const CLUSTER_FLAG_MS_STEREO: u32 = 0x02;

const CH_MODE_ZERO: u8 = 0;
const CH_MODE_CONSTANT: u8 = 1;
const CH_MODE_SPECTRAL: u8 = 2;
const CH_MODE_WAVE_DELTA: u8 = 3;
const CH_MODE_PREEMPH_SPECTRAL: u8 = 4;

#[derive(Clone, Default)]
pub(crate) struct LosslessClusterParts {
    pub flags: u32,
    pub meta: Vec<u8>,
    pub quot: Vec<u8>,
    pub micro: Vec<u8>,
    pub rem: Vec<u8>,
}

#[derive(Clone, Default)]
struct CandStreams {
    meta: Vec<u8>,
    quot: Vec<u8>,
    micro: Vec<u8>,
    rem: Vec<u8>,
}

impl CandStreams {
    fn compressed_cost(&self) -> usize {
        solid_compress_multistream(&[&self.meta, &self.quot, &self.micro], 16_384).len()
            + self.rem.len()
    }
}

pub fn encode_lossless_qaa(
    interleaved_pcm: &[i32],
    channels: u8,
    sample_rate: u32,
    precision: SamplePrecision,
    solid_clusters: bool,
) -> Result<Vec<u8>, QuaAudioError> {
    let ch = channels as usize;
    if ch == 0 || ch > 8 {
        return Err(QuaAudioError::Unsupported(format!(
            "unsupported channel count {ch}"
        )));
    }
    if interleaved_pcm.len() % ch != 0 {
        return Err(QuaAudioError::InvalidFormat(
            "interleaved_pcm length not divisible by channels".into(),
        ));
    }
    let total_samples = (interleaved_pcm.len() / ch) as u64;
    let audio_crc32 = crc32_i32_samples(interleaved_pcm);

    // 1. Exact leading & trailing digital silence trimming
    let mut lead = 0usize;
    let total_frames_samples = total_samples as usize;
    while lead < total_frames_samples {
        let base = lead * ch;
        if interleaved_pcm[base..base + ch].iter().any(|&x| x != 0) {
            break;
        }
        lead += 1;
    }

    let mut trail = 0usize;
    if lead < total_frames_samples {
        while trail < total_frames_samples - lead {
            let idx = total_frames_samples - 1 - trail;
            let base = idx * ch;
            if interleaved_pcm[base..base + ch].iter().any(|&x| x != 0) {
                break;
            }
            trail += 1;
        }
    }

    let active_len = total_frames_samples - lead - trail;
    let cluster_frames = DEFAULT_CLUSTER_FRAMES as u16;
    let cluster_samples = (cluster_frames as usize) * FRAME_SAMPLES;

    let header = QaaHeader {
        version: FORMAT_VERSION,
        mode: CodecMode::Lossless,
        solid_clusters,
        precision,
        channels,
        sample_rate,
        total_samples,
        leading_silent_samples: lead as u64,
        trailing_silent_samples: trail as u64,
        cluster_frames,
        audio_crc32,
    };

    let num_clusters = if active_len == 0 {
        0
    } else {
        (active_len + cluster_samples - 1) / cluster_samples
    };

    let mut entries = Vec::with_capacity(num_clusters);
    let mut payloads = Vec::with_capacity(num_clusters);

    let active_pcm = &interleaved_pcm[lead * ch..(lead + active_len) * ch];
    for c_idx in 0..num_clusters {
        let s_off = c_idx * cluster_samples;
        let s_cnt = (active_len - s_off).min(cluster_samples);
        let slice = &active_pcm[s_off * ch..(s_off + s_cnt) * ch];
        let (flags, payload) = encode_lossless_cluster(slice, ch, s_cnt, solid_clusters);
        entries.push(ClusterEntry {
            sample_offset: (lead + s_off) as u64,
            sample_count: s_cnt as u32,
            compressed_size: payload.len() as u32,
            flags,
        });
        payloads.push(payload);
    }

    let mut out = Vec::new();
    header.encode(&mut out);
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for e in &entries {
        out.extend_from_slice(&e.sample_offset.to_le_bytes());
        out.extend_from_slice(&e.sample_count.to_le_bytes());
        out.extend_from_slice(&e.compressed_size.to_le_bytes());
        out.extend_from_slice(&e.flags.to_le_bytes());
    }
    for p in &payloads {
        out.extend_from_slice(p);
    }
    Ok(out)
}

/// Encode a single cluster into separated `(meta, quot, micro, rem)` sub-streams so `.qaab`
/// solid banks can concatenate homogeneous streams across tracks before solid compression.
pub(crate) fn encode_lossless_cluster_parts(
    interleaved_slice: &[i32],
    ch: usize,
    sample_count: usize,
) -> LosslessClusterParts {
    let mut chans = vec![vec![0i32; sample_count]; ch];
    let mut any_nonzero = false;
    for i in 0..sample_count {
        let base = i * ch;
        for c in 0..ch {
            let v = interleaved_slice[base + c];
            if v != 0 {
                any_nonzero = true;
            }
            chans[c][i] = v;
        }
    }

    if !any_nonzero {
        return LosslessClusterParts {
            flags: CLUSTER_FLAG_ALL_ZERO,
            ..Default::default()
        };
    }

    let mut flags = 0u32;
    if ch >= 2 {
        let raw_cost: u64 = chans[0]
            .iter()
            .zip(chans[1].iter())
            .step_by(4)
            .map(|(&l, &r)| (l as i64).unsigned_abs() + (r as i64).unsigned_abs())
            .sum();
        let ms_cost: u64 = chans[0]
            .iter()
            .zip(chans[1].iter())
            .step_by(4)
            .map(|(&l, &r)| {
                let s = (l as i64) - (r as i64);
                let m = (r as i64) + (s >> 1);
                m.unsigned_abs() + s.unsigned_abs()
            })
            .sum();
        if ms_cost <= raw_cost + (raw_cost >> 5) {
            let (left, right) = chans.split_at_mut(1);
            lossless_ms_forward(&mut left[0], &mut right[0]);
            flags |= CLUSTER_FLAG_MS_STEREO;
        }
    }

    let mut parts = LosslessClusterParts {
        flags,
        ..Default::default()
    };
    for chan in &chans {
        encode_channel_cluster(chan, &mut parts);
    }
    parts
}

fn encode_lossless_cluster(
    interleaved_slice: &[i32],
    ch: usize,
    sample_count: usize,
    solid_clusters: bool,
) -> (u32, Vec<u8>) {
    let parts = encode_lossless_cluster_parts(interleaved_slice, ch, sample_count);
    if (parts.flags & CLUSTER_FLAG_ALL_ZERO) != 0 {
        return (parts.flags, Vec::new());
    }
    let window = if solid_clusters { 262_144 } else { 4096 };
    let comp_streams =
        solid_compress_multistream(&[&parts.meta, &parts.quot, &parts.micro], window);
    let mut payload = Vec::with_capacity(comp_streams.len() + parts.rem.len() + 10);
    write_varint(&mut payload, comp_streams.len() as u64);
    payload.extend_from_slice(&comp_streams);
    write_varint(&mut payload, parts.rem.len() as u64);
    payload.extend_from_slice(&parts.rem);
    (parts.flags, payload)
}

fn encode_channel_cluster(chan: &[i32], out_parts: &mut LosslessClusterParts) {
    let n = chan.len();
    if chan.iter().all(|&x| x == 0) {
        out_parts.meta.push(CH_MODE_ZERO);
        return;
    }
    let first = chan[0];
    if chan.iter().all(|&x| x == first) {
        out_parts.meta.push(CH_MODE_CONSTANT);
        write_varint(&mut out_parts.meta, zigzag_encode(first) as u64);
        return;
    }

    // Detect wasted LSB shift across all non-zero samples in channel cluster
    let mut or_bits = 0u32;
    for &v in chan {
        or_bits |= v.unsigned_abs();
    }
    let lsb_shift = if or_bits == 0 {
        0u8
    } else {
        or_bits.trailing_zeros().min(24) as u8
    };

    let num_frames = (n + FRAME_SAMPLES - 1) / FRAME_SAMPLES;
    let padded_len = num_frames * FRAME_SAMPLES;
    let mut work = vec![0i32; padded_len];
    if lsb_shift == 0 {
        work[..n].copy_from_slice(chan);
    } else {
        for (dst, &src) in work[..n].iter_mut().zip(chan.iter()) {
            *dst = src >> lsb_shift;
        }
    }

    // Estimate 2-tap Q6 pre-emphasis coefficients for spectral flattening
    let (mut c1_q6, mut c2_q6) = (0i32, 0i32);
    {
        let mut r0 = 0.0f64;
        let mut r1 = 0.0f64;
        let mut r2 = 0.0f64;
        for i in 2..n.min(16_384) {
            let x0 = work[i] as f64;
            let x1 = work[i - 1] as f64;
            let x2 = work[i - 2] as f64;
            r0 += x0 * x0;
            r1 += x0 * x1;
            r2 += x0 * x2;
        }
        if r0 > 1e-6 {
            let det = r0 * r0 - r1 * r1;
            if det > 1e-6 * r0 * r0 {
                let a1 = (r0 * r1 - r1 * r2) / det;
                let a2 = (r0 * r2 - r1 * r1) / det;
                c1_q6 = (a1 * 64.0).round().clamp(-120.0, 120.0) as i32;
                c2_q6 = (a2 * 64.0).round().clamp(-96.0, 96.0) as i32;
            }
        }
    }

    // Candidate A: Direct Spectral IntMDCT
    let mut cand_a = CandStreams::default();
    cand_a.meta.push(lsb_shift);
    encode_spectral_frames_payload(&work, &mut cand_a);
    let mut best_mode = CH_MODE_SPECTRAL;
    let mut best_cost = cand_a.compressed_cost();
    let mut best_cand = cand_a;

    // Candidate B: Reversible 2-Tap Pre-Emphasized IntMDCT
    if c1_q6 != 0 || c2_q6 != 0 {
        let mut pre_work = vec![0i32; padded_len];
        let mut x1 = 0i64;
        let mut x2 = 0i64;
        for i in 0..n {
            let cur = work[i] as i64;
            let pred = ((c1_q6 as i64) * x1 + (c2_q6 as i64) * x2 + 32) >> 6;
            pre_work[i] = (cur - pred) as i32;
            x2 = x1;
            x1 = cur;
        }
        let mut cand_b = CandStreams::default();
        cand_b.meta.push(lsb_shift);
        cand_b.meta.push(zigzag_encode(c1_q6) as u8);
        cand_b.meta.push(zigzag_encode(c2_q6) as u8);
        encode_spectral_frames_payload(&pre_work, &mut cand_b);
        let cost_b = cand_b.compressed_cost();
        if cost_b < best_cost {
            best_mode = CH_MODE_PREEMPH_SPECTRAL;
            best_cost = cost_b;
            best_cand = cand_b;
        }
    }

    // Candidate C: Time-domain adaptive Order-8 Integer Levinson-Durbin LPC + Rice/Micro coder
    let mut cand_c = CandStreams::default();
    cand_c.meta.push(lsb_shift);
    encode_wave_delta_channel(&work[..n], &mut cand_c);
    let cost_c = cand_c.compressed_cost();
    if cost_c < best_cost {
        best_mode = CH_MODE_WAVE_DELTA;
        best_cand = cand_c;
    }

    out_parts.meta.push(best_mode);
    write_varint(&mut out_parts.meta, best_cand.rem.len() as u64);
    out_parts.meta.extend_from_slice(&best_cand.meta);
    out_parts.quot.extend_from_slice(&best_cand.quot);
    out_parts.micro.extend_from_slice(&best_cand.micro);
    out_parts.rem.extend_from_slice(&best_cand.rem);
}

/// Pure-integer backward-adaptive 2nd-order sinusoidal predictor across previous active frames.
/// Models non-bin-centered harmonics and exponentially damped/swelling partials using exact 2x2
/// integer regularized normal equations over `(k-1..=k+1)` with zero floating-point operations.
#[inline]
fn predict_bin_backward_ar2(
    k: usize,
    active_run_len: usize,
    prev1: &[i32; FRAME_SAMPLES],
    prev2: &[i32; FRAME_SAMPLES],
    prev3: &[i32; FRAME_SAMPLES],
    prev4: &[i32; FRAME_SAMPLES],
) -> i32 {
    if active_run_len == 0 {
        return 0;
    }
    if active_run_len == 1 {
        return prev1[k];
    }
    if active_run_len == 2 {
        return prev2[k].wrapping_neg();
    }

    let lo = k.saturating_sub(1);
    let hi = (k + 1).min(FRAME_SAMPLES - 1);

    let mut peak = 0u32;
    for j in lo..=hi {
        peak = peak
            .max(prev1[j].unsigned_abs())
            .max(prev2[j].unsigned_abs())
            .max(prev3[j].unsigned_abs());
        if active_run_len >= 4 {
            peak = peak.max(prev4[j].unsigned_abs());
        }
    }
    if peak == 0 {
        return 0;
    }

    let bit_width = 32 - peak.leading_zeros();
    let shift = bit_width.saturating_sub(13);

    let mut suu: i128 = 0;
    let mut svv: i128 = 0;
    let mut suv: i128 = 0;
    let mut syu: i128 = 0;
    let mut syv: i128 = 0;

    for j in lo..=hi {
        let y = (prev1[j] >> shift) as i128;
        let u = (prev2[j] >> shift) as i128;
        let v = (prev3[j] >> shift) as i128;
        suu += u * u * 2;
        svv += v * v * 2;
        suv += u * v * 2;
        syu += y * u * 2;
        syv += y * v * 2;
        if active_run_len >= 4 {
            let y2 = u;
            let u2 = v;
            let v2 = (prev4[j] >> shift) as i128;
            suu += u2 * u2;
            svv += v2 * v2;
            suv += u2 * v2;
            syu += y2 * u2;
            syv += y2 * v2;
        }
    }

    let reg = ((suu + svv) >> 8).max(16);
    let suu_r = suu + reg;
    let svv_r = svv + reg;
    let det = suu_r * svv_r - suv * suv;
    if det <= 0 {
        return prev2[k].wrapping_neg();
    }

    let a1_q8 = (((syu * svv_r - syv * suv) << 8) / det).clamp(-560, 560) as i64;
    let a2_q8 = (((suu_r * syv - suv * syu) << 8) / det).clamp(-320, 320) as i64;
    (((a1_q8 * (prev1[k] as i64) + a2_q8 * (prev2[k] as i64)) + 128) >> 8) as i32
}

#[derive(Clone, Copy)]
enum SpecPred {
    Base(u8),              // 0=Raw, 1=prev1, 2=-prev2, 3=backward_ar2
    ScaledLag2(i8),        // 0xF4, gq in -96..=96
    ForwardAr2(i16, i16),  // 0xF5, (a1_q7, a2_q7)
    WarpedLag2(isize, i8), // 0xF6, (dk in -3..=3, gq in -96..=96)
}

fn encode_spectral_frames_payload(padded_work: &[i32], out: &mut CandStreams) {
    let num_frames = padded_work.len() / FRAME_SAMPLES;
    let mut spec_buf = padded_work.to_vec();
    let mut frame_active = vec![false; num_frames];
    let mut short_flags = vec![false; num_frames];

    for f in 0..num_frames {
        let slice = &spec_buf[f * FRAME_SAMPLES..(f + 1) * FRAME_SAMPLES];
        if slice.iter().any(|&x| x != 0) {
            frame_active[f] = true;
            let mut max_sub = 0u64;
            let mut sum_sub = 1u64;
            for sb in 0..SHORT_BLOCKS_PER_FRAME {
                let sub = &slice[sb * SHORT_SAMPLES..(sb + 1) * SHORT_SAMPLES];
                let e: u64 = sub.iter().map(|&x| x.unsigned_abs() as u64).sum();
                if e > max_sub {
                    max_sub = e;
                }
                sum_sub += e;
            }
            if max_sub * 8 > sum_sub * 5 {
                short_flags[f] = true;
            }
        }
    }

    let mut run_start = None;
    for f in 0..=num_frames {
        let active = f < num_frames && frame_active[f];
        match (run_start, active) {
            (None, true) => run_start = Some(f),
            (Some(s), false) => {
                int_mdct_cluster_forward(
                    &mut spec_buf[s * FRAME_SAMPLES..f * FRAME_SAMPLES],
                    &short_flags[s..f],
                );
                run_start = None;
            }
            _ => {}
        }
    }

    write_varint(&mut out.meta, num_frames as u64);

    let bitmap_bytes = (num_frames + 7) / 8;
    let mut active_bmp = vec![0u8; bitmap_bytes];
    let mut short_bits = Vec::new();
    for f in 0..num_frames {
        if frame_active[f] {
            active_bmp[f >> 3] |= 1 << (f & 7);
            short_bits.push(u8::from(short_flags[f]));
        }
    }
    out.meta.extend_from_slice(&active_bmp);

    let short_bmp_len = (short_bits.len() + 7) / 8;
    let mut short_bmp = vec![0u8; short_bmp_len];
    for (i, &b) in short_bits.iter().enumerate() {
        if b != 0 {
            short_bmp[i >> 3] |= 1 << (i & 7);
        }
    }
    out.meta.extend_from_slice(&short_bmp);

    let mut rem_writer = BitWriter::with_capacity(padded_work.len() / 3);
    let mut prev1 = [0i32; FRAME_SAMPLES];
    let mut prev2 = [0i32; FRAME_SAMPLES];
    let mut prev3 = [0i32; FRAME_SAMPLES];
    let mut prev4 = [0i32; FRAME_SAMPLES];
    let mut active_run_len = 0usize;
    let mut zz_tmp = Vec::with_capacity(128);
    let mut ar2_cache = Vec::with_capacity(128);

    for f in 0..num_frames {
        if !frame_active[f] {
            prev4 = [0i32; FRAME_SAMPLES];
            prev3 = [0i32; FRAME_SAMPLES];
            prev2 = [0i32; FRAME_SAMPLES];
            prev1 = [0i32; FRAME_SAMPLES];
            active_run_len = 0;
            continue;
        }
        let frame = &spec_buf[f * FRAME_SAMPLES..(f + 1) * FRAME_SAMPLES];

        // 32-bit band activity bitmap (empty bands omitted)
        let mut band_mask = 0u32;
        for b in 0..NUM_BANDS {
            let s = LONG_BAND_EDGES[b];
            let e = LONG_BAND_EDGES[b + 1];
            if frame[s..e].iter().any(|&v| v != 0) {
                band_mask |= 1u32 << b;
            }
        }
        out.meta.extend_from_slice(&band_mask.to_le_bytes());

        for b in 0..NUM_BANDS {
            if (band_mask & (1u32 << b)) == 0 {
                continue;
            }
            let s = LONG_BAND_EDGES[b];
            let e = LONG_BAND_EDGES[b + 1];
            let len = e - s;

            let mut best_pred = SpecPred::Base(0);
            let mut best_norm: u64 = frame[s..e].iter().map(|&x| x.unsigned_abs() as u64).sum();

            if !short_flags[f] && active_run_len >= 1 {
                let norm1: u64 = (s..e)
                    .map(|k| ((frame[k] as i64) - (prev1[k] as i64)).unsigned_abs())
                    .sum();
                if norm1 + 6 < best_norm {
                    best_norm = norm1;
                    best_pred = SpecPred::Base(1);
                }

                if active_run_len >= 2 {
                    let norm2: u64 = (s..e)
                        .map(|k| ((frame[k] as i64) + (prev2[k] as i64)).unsigned_abs())
                        .sum();
                    if norm2 + 6 < best_norm {
                        best_norm = norm2;
                        best_pred = SpecPred::Base(2);
                    }
                }

                // Deterministic pure-integer backward-adaptive AR(2) (zero extra header bits!)
                if active_run_len >= 3 {
                    ar2_cache.clear();
                    let mut norm3: u64 = 0;
                    for k in s..e {
                        let p = predict_bin_backward_ar2(
                            k,
                            active_run_len,
                            &prev1,
                            &prev2,
                            &prev3,
                            &prev4,
                        );
                        ar2_cache.push(p);
                        norm3 += ((frame[k] as i64) - (p as i64)).unsigned_abs();
                    }
                    if norm3 + 6 < best_norm {
                        best_norm = norm3;
                        best_pred = SpecPred::Base(3);
                    }
                }

                // Scaled Lag-2 (0xF4)
                if active_run_len >= 2 {
                    let mut dot: i128 = 0;
                    let mut den: i128 = 0;
                    for k in s..e {
                        let p2 = prev2[k] as i128;
                        dot += (frame[k] as i128) * p2;
                        den += p2 * p2;
                    }
                    if den > 64 {
                        let gq = ((dot * 64 + (if dot >= 0 { den / 2 } else { -den / 2 })) / den)
                            .clamp(-96, 96) as i8;
                        if gq != 0 && gq != -64 {
                            let gi = gq as i64;
                            let norm_g: u64 = (s..e)
                                .map(|k| {
                                    let p = (gi * (prev2[k] as i64) + 32) >> 6;
                                    ((frame[k] as i64) - p).unsigned_abs()
                                })
                                .sum();
                            if norm_g + 14 < best_norm {
                                best_norm = norm_g;
                                best_pred = SpecPred::ScaledLag2(gq);
                            }
                        }
                    }
                }

                // Forward Band AR(2) (0xF5)
                if active_run_len >= 2 && len >= 4 {
                    let (mut suu, mut svv, mut suv, mut syu, mut syv) =
                        (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
                    for k in s..e {
                        let y = frame[k] as f64;
                        let u = prev1[k] as f64;
                        let v = prev2[k] as f64;
                        suu += u * u;
                        svv += v * v;
                        suv += u * v;
                        syu += y * u;
                        syv += y * v;
                    }
                    let reg = 1e-3 * (suu + svv) + 1.0;
                    let suu_r = suu + reg;
                    let svv_r = svv + reg;
                    let det = suu_r * svv_r - suv * suv;
                    if det > 1e-6 * (suu + 1.0) * (svv + 1.0) {
                        let a1 = (syu * svv_r - syv * suv) / det;
                        let a2 = (suu_r * syv - suv * syu) / det;
                        let a1_q7 = (a1 * 128.0).round().clamp(-320.0, 320.0) as i16;
                        let a2_q7 = (a2 * 128.0).round().clamp(-192.0, 192.0) as i16;
                        let a1i = a1_q7 as i64;
                        let a2i = a2_q7 as i64;
                        let norm_f: u64 = (s..e)
                            .map(|k| {
                                let p =
                                    (a1i * (prev1[k] as i64) + a2i * (prev2[k] as i64) + 64) >> 7;
                                ((frame[k] as i64) - p).unsigned_abs()
                            })
                            .sum();
                        if norm_f + 24 < best_norm {
                            best_norm = norm_f;
                            best_pred = SpecPred::ForwardAr2(a1_q7, a2_q7);
                        }
                    }
                }

                // Pitch-Warped Lag-2 (0xF6): track vibrato/intonation sweeps prev2[k + dk]
                if b < 22 && active_run_len >= 2 {
                    for dk in [-3isize, -2, -1, 1, 2, 3] {
                        let mut dot: i128 = 0;
                        let mut den: i128 = 0;
                        for k in s..e {
                            let sk =
                                ((k as isize) + dk).clamp(0, FRAME_SAMPLES as isize - 1) as usize;
                            let p2 = prev2[sk] as i128;
                            dot += (frame[k] as i128) * p2;
                            den += p2 * p2;
                        }
                        if den > 64 {
                            let gq = ((dot * 64 + (if dot >= 0 { den / 2 } else { -den / 2 }))
                                / den)
                                .clamp(-96, 96) as i8;
                            let gi = gq as i64;
                            let norm_w: u64 = (s..e)
                                .map(|k| {
                                    let sk = ((k as isize) + dk)
                                        .clamp(0, FRAME_SAMPLES as isize - 1)
                                        as usize;
                                    let p = (gi * (prev2[sk] as i64) + 32) >> 6;
                                    ((frame[k] as i64) - p).unsigned_abs()
                                })
                                .sum();
                            if norm_w + 24 < best_norm {
                                best_norm = norm_w;
                                best_pred = SpecPred::WarpedLag2(dk, gq);
                            }
                        }
                    }
                }
            }

            zz_tmp.clear();
            let mut max_zz = 0u32;
            match best_pred {
                SpecPred::Base(3) => {
                    for (i, k) in (s..e).enumerate() {
                        let zz = zigzag_encode(frame[k].wrapping_sub(ar2_cache[i]));
                        max_zz = max_zz.max(zz);
                        zz_tmp.push(zz);
                    }
                }
                SpecPred::Base(p) => {
                    for k in s..e {
                        let res = match p {
                            1 => frame[k].wrapping_sub(prev1[k]),
                            2 => frame[k].wrapping_add(prev2[k]),
                            _ => frame[k],
                        };
                        let zz = zigzag_encode(res);
                        max_zz = max_zz.max(zz);
                        zz_tmp.push(zz);
                    }
                }
                SpecPred::ScaledLag2(gq) => {
                    let gi = gq as i64;
                    for k in s..e {
                        let p = ((gi * (prev2[k] as i64) + 32) >> 6) as i32;
                        let zz = zigzag_encode(frame[k].wrapping_sub(p));
                        max_zz = max_zz.max(zz);
                        zz_tmp.push(zz);
                    }
                }
                SpecPred::ForwardAr2(a1_q7, a2_q7) => {
                    let a1i = a1_q7 as i64;
                    let a2i = a2_q7 as i64;
                    for k in s..e {
                        let p =
                            ((a1i * (prev1[k] as i64) + a2i * (prev2[k] as i64) + 64) >> 7) as i32;
                        let zz = zigzag_encode(frame[k].wrapping_sub(p));
                        max_zz = max_zz.max(zz);
                        zz_tmp.push(zz);
                    }
                }
                SpecPred::WarpedLag2(dk, gq) => {
                    let gi = gq as i64;
                    for k in s..e {
                        let sk = ((k as isize) + dk).clamp(0, FRAME_SAMPLES as isize - 1) as usize;
                        let p = ((gi * (prev2[sk] as i64) + 32) >> 6) as i32;
                        let zz = zigzag_encode(frame[k].wrapping_sub(p));
                        max_zz = max_zz.max(zz);
                        zz_tmp.push(zz);
                    }
                }
            }

            match best_pred {
                SpecPred::Base(p) => {
                    if max_zz == 0 {
                        out.meta.push(0xF0 | (p & 0x03));
                    } else if max_zz <= 2 {
                        out.meta.push(0xF8 | (p & 0x03));
                        pack_base3_quintets(&zz_tmp, &mut out.micro);
                    } else if max_zz <= 4 {
                        out.meta.push(0xFC | (p & 0x03));
                        pack_base5_triplets(&zz_tmp, &mut out.micro);
                    } else {
                        let rice_k = optimal_rice_k(&zz_tmp);
                        out.meta.push((p & 0x03) | (rice_k << 2));
                        debug_assert_eq!(zz_tmp.len(), len);
                        split_rice_band(&zz_tmp, rice_k, &mut out.quot, &mut rem_writer);
                    }
                }
                SpecPred::ScaledLag2(gq) => {
                    out.meta.push(0xF4);
                    out.meta.push(zigzag_encode(gq as i32) as u8);
                    crate::entropy::rans::emit_residual_band_subhdr(
                        &zz_tmp,
                        &mut out.meta,
                        &mut out.quot,
                        &mut out.micro,
                        &mut rem_writer,
                    );
                }
                SpecPred::ForwardAr2(a1_q7, a2_q7) => {
                    out.meta.push(0xF5);
                    write_varint(&mut out.meta, zigzag_encode(a1_q7 as i32) as u64);
                    write_varint(&mut out.meta, zigzag_encode(a2_q7 as i32) as u64);
                    crate::entropy::rans::emit_residual_band_subhdr(
                        &zz_tmp,
                        &mut out.meta,
                        &mut out.quot,
                        &mut out.micro,
                        &mut rem_writer,
                    );
                }
                SpecPred::WarpedLag2(dk, gq) => {
                    out.meta.push(0xF6);
                    out.meta.push((dk + 3) as u8);
                    out.meta.push(zigzag_encode(gq as i32) as u8);
                    crate::entropy::rans::emit_residual_band_subhdr(
                        &zz_tmp,
                        &mut out.meta,
                        &mut out.quot,
                        &mut out.micro,
                        &mut rem_writer,
                    );
                }
            }
        }

        prev4.copy_from_slice(&prev3);
        prev3.copy_from_slice(&prev2);
        prev2.copy_from_slice(&prev1);
        prev1.copy_from_slice(frame);
        active_run_len += 1;
    }

    out.rem = rem_writer.finish();
}

#[inline]
fn push_hist(hist: &mut [i32; 8], v: i32) {
    hist[7] = hist[6];
    hist[6] = hist[5];
    hist[5] = hist[4];
    hist[4] = hist[3];
    hist[3] = hist[2];
    hist[2] = hist[1];
    hist[1] = hist[0];
    hist[0] = v;
}

/// Classical Levinson-Durbin autocorrelation order-8 integer LPC solver (`Q10` coefficients).
fn fit_lpc8_q10(seg: &[i32]) -> Option<[i16; 8]> {
    let n = seg.len();
    if n < 32 {
        return None;
    }
    let mut win = Vec::with_capacity(n);
    let denom = (n - 1) as f64;
    for (i, &v) in seg.iter().enumerate() {
        let w = 0.5 * (1.0 - (2.0 * PI * (i as f64) / denom).cos());
        win.push((v as f64) * w);
    }

    let mut r = [0.0f64; 9];
    for lag in 0..=8 {
        let mut s = 0.0f64;
        for i in lag..n {
            s += win[i] * win[i - lag];
        }
        r[lag] = s;
    }
    if r[0] <= 1.0 {
        return None;
    }
    r[0] = r[0] * 1.0002 + 1e-6;

    let mut a = [0.0f64; 9];
    let mut e = r[0];
    for m in 1..=8 {
        let mut acc = r[m];
        for j in 1..m {
            acc -= a[j] * r[m - j];
        }
        let k = (acc / e).clamp(-0.995, 0.995);
        let mut next = a;
        next[m] = k;
        for j in 1..m {
            next[j] = a[j] - k * a[m - j];
        }
        a = next;
        e *= (1.0 - k * k).max(1e-6);
        if e <= 1e-9 {
            break;
        }
    }

    let mut q = [0i16; 8];
    for m in 0..8 {
        q[m] = (a[m + 1] * 1024.0).round().clamp(-2048.0, 2048.0) as i16;
    }
    Some(q)
}

fn encode_wave_delta_channel(samples: &[i32], out: &mut CandStreams) {
    let block_len = 512usize;
    let num_blocks = (samples.len() + block_len - 1) / block_len;
    write_varint(&mut out.meta, num_blocks as u64);

    let mut rem_writer = BitWriter::with_capacity(samples.len() / 2);
    let mut hist = [0i32; 8];
    let mut zz = Vec::with_capacity(block_len);

    for b in 0..num_blocks {
        let s = b * block_len;
        let e = (s + block_len).min(samples.len());
        let seg = &samples[s..e];
        if seg.iter().all(|&x| x == 0) && hist.iter().all(|&x| x == 0) {
            out.meta.push(0xFF);
            continue;
        }

        // Fixed predictors 0, 1, 2
        let mut best_ord = 0u8;
        let mut best_cost = u64::MAX;
        for ord in 0..=2u8 {
            let mut h = hist;
            let mut cost = 0u64;
            for &v in seg {
                let pred = match ord {
                    0 => 0,
                    1 => h[0],
                    _ => h[0].wrapping_mul(2).wrapping_sub(h[1]),
                };
                cost += ((v as i64) - (pred as i64)).unsigned_abs();
                push_hist(&mut h, v);
            }
            if cost < best_cost {
                best_cost = cost;
                best_ord = ord;
            }
        }

        // Adaptive Order-8 Integer Levinson-Durbin LPC
        let mut best_lpc: Option<[i16; 8]> = None;
        if let Some(q10) = fit_lpc8_q10(seg) {
            let mut h = hist;
            let mut lpc_cost = 0u64;
            for &v in seg {
                let mut acc = 0i64;
                for m in 0..8 {
                    acc += (q10[m] as i64) * (h[m] as i64);
                }
                let pred = ((acc + 512) >> 10) as i32;
                lpc_cost += ((v as i64) - (pred as i64)).unsigned_abs();
                push_hist(&mut h, v);
            }
            if lpc_cost * 100 < best_cost * 92 && lpc_cost + 64 < best_cost {
                best_cost = lpc_cost;
                best_lpc = Some(q10);
            }
        }

        let _ = best_cost;
        zz.clear();
        let mut max_zz = 0u32;
        if let Some(q10) = best_lpc {
            for &v in seg {
                let mut acc = 0i64;
                for m in 0..8 {
                    acc += (q10[m] as i64) * (hist[m] as i64);
                }
                let pred = ((acc + 512) >> 10) as i32;
                let res = zigzag_encode(v.wrapping_sub(pred));
                max_zz = max_zz.max(res);
                zz.push(res);
                push_hist(&mut hist, v);
            }
            out.meta.push(0xFE);
            for &c in &q10 {
                write_varint(&mut out.meta, zigzag_encode(c as i32) as u64);
            }
            crate::entropy::rans::emit_residual_band_subhdr(
                &zz,
                &mut out.meta,
                &mut out.quot,
                &mut out.micro,
                &mut rem_writer,
            );
        } else {
            for &v in seg {
                let pred = match best_ord {
                    0 => 0,
                    1 => hist[0],
                    _ => hist[0].wrapping_mul(2).wrapping_sub(hist[1]),
                };
                let res = zigzag_encode(v.wrapping_sub(pred));
                max_zz = max_zz.max(res);
                zz.push(res);
                push_hist(&mut hist, v);
            }
            if max_zz == 0 {
                out.meta.push(0xF0 | (best_ord & 0x03));
            } else if max_zz <= 2 {
                out.meta.push(0xF4 | (best_ord & 0x03));
                pack_base3_quintets(&zz, &mut out.micro);
            } else if max_zz <= 4 {
                out.meta.push(0xF8 | (best_ord & 0x03));
                pack_base5_triplets(&zz, &mut out.micro);
            } else {
                let rice_k = optimal_rice_k(&zz);
                out.meta.push((best_ord & 0x03) | (rice_k << 2));
                split_rice_band(&zz, rice_k, &mut out.quot, &mut rem_writer);
            }
        }
    }

    out.rem = rem_writer.finish();
}

pub fn decode_lossless_qaa(bytes: &[u8], header: &QaaHeader) -> Result<Vec<i32>, QuaAudioError> {
    let ch = header.channels as usize;
    let total_samples = header.total_samples as usize;
    if bytes.len() < QaaHeader::FIXED_LEN + 4 {
        return Err(QuaAudioError::InvalidFormat(
            "truncated QAA1 cluster count".into(),
        ));
    }
    let mut pos = QaaHeader::FIXED_LEN;
    let num_clusters = u32::from_le_bytes(bytes[pos..pos + 4].try_into().unwrap()) as usize;
    pos += 4;

    if pos + num_clusters * 20 > bytes.len() {
        return Err(QuaAudioError::InvalidFormat(
            "truncated QAA1 cluster table".into(),
        ));
    }
    let mut entries = Vec::with_capacity(num_clusters);
    for _ in 0..num_clusters {
        let sample_offset = u64::from_le_bytes(bytes[pos..pos + 8].try_into().unwrap());
        let sample_count = u32::from_le_bytes(bytes[pos + 8..pos + 12].try_into().unwrap());
        let compressed_size = u32::from_le_bytes(bytes[pos + 12..pos + 16].try_into().unwrap());
        let flags = u32::from_le_bytes(bytes[pos + 16..pos + 20].try_into().unwrap());
        pos += 20;
        entries.push(ClusterEntry {
            sample_offset,
            sample_count,
            compressed_size,
            flags,
        });
    }

    let mut out_pcm = vec![0i32; total_samples * ch];
    for entry in &entries {
        let c_len = entry.compressed_size as usize;
        if pos + c_len > bytes.len() {
            return Err(QuaAudioError::CorruptedStream(
                "truncated lossless cluster payload".into(),
            ));
        }
        let payload = &bytes[pos..pos + c_len];
        pos += c_len;

        let s_off = entry.sample_offset as usize;
        let s_cnt = entry.sample_count as usize;
        if s_off + s_cnt > total_samples {
            return Err(QuaAudioError::CorruptedStream(
                "cluster sample bounds exceed total_samples".into(),
            ));
        }
        let dst = &mut out_pcm[s_off * ch..(s_off + s_cnt) * ch];
        decode_lossless_cluster(payload, entry.flags, ch, s_cnt, dst)?;
    }

    let actual_crc = crc32_i32_samples(&out_pcm);
    if actual_crc != header.audio_crc32 {
        return Err(QuaAudioError::CorruptedStream(format!(
            "lossless CRC-32 mismatch: expected {:08x}, got {:08x}",
            header.audio_crc32, actual_crc
        )));
    }

    Ok(out_pcm)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn decode_lossless_cluster_from_parts(
    flags: u32,
    meta: &[u8],
    quot: &[u8],
    micro: &[u8],
    rem_bytes: &[u8],
    ch: usize,
    sample_count: usize,
    dst_interleaved: &mut [i32],
) -> Result<(), QuaAudioError> {
    if (flags & CLUSTER_FLAG_ALL_ZERO) != 0 {
        dst_interleaved.fill(0);
        return Ok(());
    }

    let mut mpos = 0usize;
    let mut qpos = 0usize;
    let mut upos = 0usize;
    let mut rpos = 0usize;
    let mut chans = vec![vec![0i32; sample_count]; ch];

    for chan in &mut chans {
        decode_channel_cluster(
            meta,
            &mut mpos,
            quot,
            &mut qpos,
            micro,
            &mut upos,
            rem_bytes,
            &mut rpos,
            sample_count,
            chan,
        )?;
    }

    if ch >= 2 && (flags & CLUSTER_FLAG_MS_STEREO) != 0 {
        let (left, right) = chans.split_at_mut(1);
        lossless_ms_inverse(&mut left[0], &mut right[0]);
    }

    for i in 0..sample_count {
        let base = i * ch;
        for c in 0..ch {
            dst_interleaved[base + c] = chans[c][i];
        }
    }
    Ok(())
}

pub(crate) fn decode_lossless_cluster(
    payload: &[u8],
    flags: u32,
    ch: usize,
    sample_count: usize,
    dst_interleaved: &mut [i32],
) -> Result<(), QuaAudioError> {
    if (flags & CLUSTER_FLAG_ALL_ZERO) != 0 {
        dst_interleaved.fill(0);
        return Ok(());
    }
    let mut p = 0usize;
    let comp_len = read_varint(payload, &mut p)? as usize;
    if p + comp_len > payload.len() {
        return Err(QuaAudioError::CorruptedStream(
            "truncated lossless multistream block".into(),
        ));
    }
    let mut cpos = 0usize;
    let streams = solid_decompress_multistream(&payload[p..p + comp_len], &mut cpos, 3)?;
    p += comp_len;

    let rem_len = read_varint(payload, &mut p)? as usize;
    if p + rem_len > payload.len() {
        return Err(QuaAudioError::CorruptedStream(
            "truncated remainder block".into(),
        ));
    }
    let rem_bytes = &payload[p..p + rem_len];
    decode_lossless_cluster_from_parts(
        flags,
        &streams[0],
        &streams[1],
        &streams[2],
        rem_bytes,
        ch,
        sample_count,
        dst_interleaved,
    )
}

#[allow(clippy::too_many_arguments)]
fn decode_channel_cluster(
    meta: &[u8],
    mpos: &mut usize,
    quot: &[u8],
    qpos: &mut usize,
    micro: &[u8],
    upos: &mut usize,
    rem_bytes: &[u8],
    rpos: &mut usize,
    sample_count: usize,
    out_chan: &mut [i32],
) -> Result<(), QuaAudioError> {
    if *mpos >= meta.len() {
        return Err(QuaAudioError::CorruptedStream(
            "EOF reading channel mode".into(),
        ));
    }
    let mode = meta[*mpos];
    *mpos += 1;

    match mode {
        CH_MODE_ZERO => {
            out_chan.fill(0);
            Ok(())
        }
        CH_MODE_CONSTANT => {
            let v = zigzag_decode(read_varint(meta, mpos)? as u32);
            out_chan.fill(v);
            Ok(())
        }
        CH_MODE_WAVE_DELTA => {
            let chan_rem_len = read_varint(meta, mpos)? as usize;
            if *rpos + chan_rem_len > rem_bytes.len() {
                return Err(QuaAudioError::CorruptedStream(
                    "truncated channel remainder slice".into(),
                ));
            }
            let mut rem_reader = BitReader::new(&rem_bytes[*rpos..*rpos + chan_rem_len]);
            *rpos += chan_rem_len;

            if *mpos >= meta.len() {
                return Err(QuaAudioError::CorruptedStream(
                    "EOF reading lsb_shift".into(),
                ));
            }
            let lsb_shift = meta[*mpos];
            *mpos += 1;

            decode_wave_delta_channel(
                meta,
                mpos,
                quot,
                qpos,
                micro,
                upos,
                &mut rem_reader,
                sample_count,
                out_chan,
            )?;
            if lsb_shift > 0 {
                for v in out_chan.iter_mut() {
                    *v <<= lsb_shift;
                }
            }
            Ok(())
        }
        CH_MODE_SPECTRAL | CH_MODE_PREEMPH_SPECTRAL => {
            let chan_rem_len = read_varint(meta, mpos)? as usize;
            if *rpos + chan_rem_len > rem_bytes.len() {
                return Err(QuaAudioError::CorruptedStream(
                    "truncated spectral remainder slice".into(),
                ));
            }
            let mut rem_reader = BitReader::new(&rem_bytes[*rpos..*rpos + chan_rem_len]);
            *rpos += chan_rem_len;

            let is_pre = mode == CH_MODE_PREEMPH_SPECTRAL;
            let hdr_need = if is_pre { 3 } else { 1 };
            if *mpos + hdr_need > meta.len() {
                return Err(QuaAudioError::CorruptedStream(
                    "EOF reading spectral header".into(),
                ));
            }
            let lsb_shift = meta[*mpos];
            *mpos += 1;
            let (c1_q6, c2_q6) = if is_pre {
                let c1 = zigzag_decode(meta[*mpos] as u32) as i64;
                let c2 = zigzag_decode(meta[*mpos + 1] as u32) as i64;
                *mpos += 2;
                (c1, c2)
            } else {
                (0, 0)
            };
            let num_frames = read_varint(meta, mpos)? as usize;
            let expected_frames = (sample_count + FRAME_SAMPLES - 1) / FRAME_SAMPLES;
            if num_frames != expected_frames {
                return Err(QuaAudioError::CorruptedStream(
                    "spectral frame count mismatch".into(),
                ));
            }
            let bmp_len = (num_frames + 7) / 8;
            if *mpos + bmp_len > meta.len() {
                return Err(QuaAudioError::CorruptedStream(
                    "EOF reading active frame bitmap".into(),
                ));
            }
            let mut frame_active = vec![false; num_frames];
            let mut active_count = 0usize;
            for f in 0..num_frames {
                if (meta[*mpos + (f >> 3)] & (1 << (f & 7))) != 0 {
                    frame_active[f] = true;
                    active_count += 1;
                }
            }
            *mpos += bmp_len;

            let short_bmp_len = (active_count + 7) / 8;
            if *mpos + short_bmp_len > meta.len() {
                return Err(QuaAudioError::CorruptedStream(
                    "EOF reading short-frame bitmap".into(),
                ));
            }
            let mut short_flags = vec![false; num_frames];
            let mut a_idx = 0usize;
            for f in 0..num_frames {
                if frame_active[f] {
                    if (meta[*mpos + (a_idx >> 3)] & (1 << (a_idx & 7))) != 0 {
                        short_flags[f] = true;
                    }
                    a_idx += 1;
                }
            }
            *mpos += short_bmp_len;

            let mut spec_buf = vec![0i32; num_frames * FRAME_SAMPLES];
            let mut prev1 = [0i32; FRAME_SAMPLES];
            let mut prev2 = [0i32; FRAME_SAMPLES];
            let mut prev3 = [0i32; FRAME_SAMPLES];
            let mut prev4 = [0i32; FRAME_SAMPLES];
            let mut active_run_len = 0usize;
            let mut zz_buf = vec![0u32; 128];

            for f in 0..num_frames {
                if !frame_active[f] {
                    prev4 = [0i32; FRAME_SAMPLES];
                    prev3 = [0i32; FRAME_SAMPLES];
                    prev2 = [0i32; FRAME_SAMPLES];
                    prev1 = [0i32; FRAME_SAMPLES];
                    active_run_len = 0;
                    continue;
                }
                if *mpos + 4 > meta.len() {
                    return Err(QuaAudioError::CorruptedStream(
                        "EOF reading spectral band mask".into(),
                    ));
                }
                let band_mask = u32::from_le_bytes(meta[*mpos..*mpos + 4].try_into().unwrap());
                *mpos += 4;

                let frame = &mut spec_buf[f * FRAME_SAMPLES..(f + 1) * FRAME_SAMPLES];
                for b in 0..NUM_BANDS {
                    if (band_mask & (1u32 << b)) == 0 {
                        continue;
                    }
                    let s = LONG_BAND_EDGES[b];
                    let e = LONG_BAND_EDGES[b + 1];
                    let len = e - s;
                    if *mpos >= meta.len() {
                        return Err(QuaAudioError::CorruptedStream(
                            "EOF reading band header".into(),
                        ));
                    }
                    let hdr = meta[*mpos];
                    *mpos += 1;
                    if zz_buf.len() < len {
                        zz_buf.resize(len, 0);
                    }

                    match hdr {
                        0xF4 => {
                            if *mpos >= meta.len() {
                                return Err(QuaAudioError::CorruptedStream(
                                    "EOF reading scaled lag-2 param".into(),
                                ));
                            }
                            let gq = zigzag_decode(meta[*mpos] as u32) as i64;
                            *mpos += 1;
                            crate::entropy::rans::read_residual_band_subhdr(
                                len,
                                meta,
                                mpos,
                                quot,
                                qpos,
                                micro,
                                upos,
                                &mut rem_reader,
                                &mut zz_buf[..len],
                            )?;
                            for (i, k) in (s..e).enumerate() {
                                let res = zigzag_decode(zz_buf[i]);
                                let p = ((gq * (prev2[k] as i64) + 32) >> 6) as i32;
                                frame[k] = res.wrapping_add(p);
                            }
                        }
                        0xF5 => {
                            let a1_q7 = zigzag_decode(read_varint(meta, mpos)? as u32) as i64;
                            let a2_q7 = zigzag_decode(read_varint(meta, mpos)? as u32) as i64;
                            crate::entropy::rans::read_residual_band_subhdr(
                                len,
                                meta,
                                mpos,
                                quot,
                                qpos,
                                micro,
                                upos,
                                &mut rem_reader,
                                &mut zz_buf[..len],
                            )?;
                            for (i, k) in (s..e).enumerate() {
                                let res = zigzag_decode(zz_buf[i]);
                                let p =
                                    ((a1_q7 * (prev1[k] as i64) + a2_q7 * (prev2[k] as i64) + 64)
                                        >> 7) as i32;
                                frame[k] = res.wrapping_add(p);
                            }
                        }
                        0xF6 => {
                            if *mpos + 2 > meta.len() {
                                return Err(QuaAudioError::CorruptedStream(
                                    "EOF reading warped lag-2 params".into(),
                                ));
                            }
                            let dk_byte = meta[*mpos];
                            let gq = zigzag_decode(meta[*mpos + 1] as u32) as i64;
                            *mpos += 2;
                            if dk_byte > 6 {
                                return Err(QuaAudioError::CorruptedStream(
                                    "invalid warped lag-2 shift".into(),
                                ));
                            }
                            let dk = (dk_byte as isize) - 3;
                            crate::entropy::rans::read_residual_band_subhdr(
                                len,
                                meta,
                                mpos,
                                quot,
                                qpos,
                                micro,
                                upos,
                                &mut rem_reader,
                                &mut zz_buf[..len],
                            )?;
                            for (i, k) in (s..e).enumerate() {
                                let sk = ((k as isize) + dk).clamp(0, FRAME_SAMPLES as isize - 1)
                                    as usize;
                                let res = zigzag_decode(zz_buf[i]);
                                let p = ((gq * (prev2[sk] as i64) + 32) >> 6) as i32;
                                frame[k] = res.wrapping_add(p);
                            }
                        }
                        0xF7 => {
                            return Err(QuaAudioError::CorruptedStream(
                                "reserved spectral header 0xF7".into(),
                            ));
                        }
                        _ => {
                            let pred = if hdr >= 0xF0 { hdr & 0x03 } else { hdr & 0x03 };
                            if (0xF0..=0xF3).contains(&hdr) {
                                zz_buf[..len].fill(0);
                            } else if (0xF8..=0xFB).contains(&hdr) {
                                unpack_base3_quintets(len, micro, upos, &mut zz_buf[..len])?;
                            } else if hdr >= 0xFC {
                                unpack_base5_triplets(len, micro, upos, &mut zz_buf[..len])?;
                            } else {
                                let rice_k = hdr >> 2;
                                if rice_k > 24 {
                                    return Err(QuaAudioError::CorruptedStream(
                                        "invalid Rice k in spectral band".into(),
                                    ));
                                }
                                unsplit_rice_band(
                                    len,
                                    rice_k,
                                    quot,
                                    qpos,
                                    &mut rem_reader,
                                    &mut zz_buf[..len],
                                )?;
                            }
                            for (i, k) in (s..e).enumerate() {
                                let res = zigzag_decode(zz_buf[i]);
                                frame[k] = match pred {
                                    1 => res.wrapping_add(prev1[k]),
                                    2 => res.wrapping_sub(prev2[k]),
                                    3 => {
                                        let p = predict_bin_backward_ar2(
                                            k,
                                            active_run_len,
                                            &prev1,
                                            &prev2,
                                            &prev3,
                                            &prev4,
                                        );
                                        res.wrapping_add(p)
                                    }
                                    _ => res,
                                };
                            }
                        }
                    }
                }

                prev4.copy_from_slice(&prev3);
                prev3.copy_from_slice(&prev2);
                prev2.copy_from_slice(&prev1);
                prev1.copy_from_slice(frame);
                active_run_len += 1;
            }

            let mut run_start = None;
            for f in 0..=num_frames {
                let active = f < num_frames && frame_active[f];
                match (run_start, active) {
                    (None, true) => run_start = Some(f),
                    (Some(s), false) => {
                        int_mdct_cluster_inverse(
                            &mut spec_buf[s * FRAME_SAMPLES..f * FRAME_SAMPLES],
                            &short_flags[s..f],
                        );
                        run_start = None;
                    }
                    _ => {}
                }
            }

            out_chan.copy_from_slice(&spec_buf[..sample_count]);
            if is_pre {
                let mut x1 = 0i64;
                let mut x2 = 0i64;
                for v in out_chan.iter_mut() {
                    let pred = (c1_q6 * x1 + c2_q6 * x2 + 32) >> 6;
                    let orig = (*v as i64) + pred;
                    *v = orig as i32;
                    x2 = x1;
                    x1 = orig;
                }
            }
            if lsb_shift > 0 {
                for v in out_chan.iter_mut() {
                    *v <<= lsb_shift;
                }
            }
            Ok(())
        }
        _ => Err(QuaAudioError::CorruptedStream(format!(
            "unknown lossless channel mode {mode}"
        ))),
    }
}

#[allow(clippy::too_many_arguments)]
fn decode_wave_delta_channel(
    meta: &[u8],
    mpos: &mut usize,
    quot: &[u8],
    qpos: &mut usize,
    micro: &[u8],
    upos: &mut usize,
    rem_reader: &mut BitReader<'_>,
    sample_count: usize,
    out_chan: &mut [i32],
) -> Result<(), QuaAudioError> {
    let block_len = 512usize;
    let num_blocks = read_varint(meta, mpos)? as usize;
    let expected = (sample_count + block_len - 1) / block_len;
    if num_blocks != expected {
        return Err(QuaAudioError::CorruptedStream(
            "wave delta block count mismatch".into(),
        ));
    }
    let mut hist = [0i32; 8];
    let mut zz = vec![0u32; block_len];

    for b in 0..num_blocks {
        let s = b * block_len;
        let e = (s + block_len).min(sample_count);
        let len = e - s;
        if *mpos >= meta.len() {
            return Err(QuaAudioError::CorruptedStream(
                "EOF in wave delta block".into(),
            ));
        }
        let hdr = meta[*mpos];
        *mpos += 1;
        if hdr == 0xFF {
            out_chan[s..e].fill(0);
            hist = [0i32; 8];
            continue;
        }

        if hdr == 0xFE {
            let mut q10 = [0i16; 8];
            for slot in &mut q10 {
                *slot = zigzag_decode(read_varint(meta, mpos)? as u32) as i16;
            }
            crate::entropy::rans::read_residual_band_subhdr(
                len,
                meta,
                mpos,
                quot,
                qpos,
                micro,
                upos,
                rem_reader,
                &mut zz[..len],
            )?;
            for i in 0..len {
                let mut acc = 0i64;
                for m in 0..8 {
                    acc += (q10[m] as i64) * (hist[m] as i64);
                }
                let pred = ((acc + 512) >> 10) as i32;
                let res = zigzag_decode(zz[i]);
                let val = res.wrapping_add(pred);
                out_chan[s + i] = val;
                push_hist(&mut hist, val);
            }
            continue;
        }

        let ord = hdr & 0x03;
        if (0xF0..=0xF3).contains(&hdr) {
            zz[..len].fill(0);
        } else if (0xF4..=0xF7).contains(&hdr) {
            unpack_base3_quintets(len, micro, upos, &mut zz[..len])?;
        } else if (0xF8..=0xFB).contains(&hdr) {
            unpack_base5_triplets(len, micro, upos, &mut zz[..len])?;
        } else if hdr >= 0xFC {
            return Err(QuaAudioError::CorruptedStream(format!(
                "invalid wave delta block header {hdr:#x}"
            )));
        } else {
            let rice_k = hdr >> 2;
            if rice_k > 24 {
                return Err(QuaAudioError::CorruptedStream(
                    "invalid Rice k in wave delta block".into(),
                ));
            }
            unsplit_rice_band(len, rice_k, quot, qpos, rem_reader, &mut zz[..len])?;
        }

        for i in 0..len {
            let res = zigzag_decode(zz[i]);
            let pred = match ord {
                0 => 0,
                1 => hist[0],
                _ => hist[0].wrapping_mul(2).wrapping_sub(hist[1]),
            };
            let val = res.wrapping_add(pred);
            out_chan[s + i] = val;
            push_hist(&mut hist, val);
        }
    }
    Ok(())
}
