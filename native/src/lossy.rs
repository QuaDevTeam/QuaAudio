//! Cleanroom Perceptual & Binaural Spatial VBR Codec V2 (`CodecMode::LossyVbr`).
//!
//! Features:
//! - Full-bandwidth adaptive Princen-Bradley MDCT (2048 Long / 8x256 Short with bridge windows).
//! - Exact leading/trailing digital silence elision + mid-stream silent-frame skipping.
//! - Analytical Zwicker/Terhardt Bark simultaneous + temporal post-masking with High-Frequency
//!   Air Preservation (10-24 kHz protected from temporal masking coarsening).
//! - Binaural Spatial Stereo (`QAA-Spatial`): phase-locked M/S (<2.6 kHz ITD) + Gram-Schmidt
//!   orthogonalized panning (`alpha`) and diffuse width (`ortho_rms`) (>2.6 kHz ILD & IC) with
//!   inter-frame delta coding.
//! - Homogeneous 3-stream demux (`ctrl`, `quot`, `micro`) + packed uniform `rem` with Base-3
//!   quintets, Base-5 triplets, and Coherent High-Frequency Fine-Structure Restoration.
//! - Two-pass global VBR rate solver matching user-requested `target_ratio` accurately.

use crate::dsp::psycho::{
    compute_band_tonality, compute_perceptual_step_offsets_temporal_db, dequantize_band_rms,
    detect_transient_in_lookahead, plan_window_shapes, quantize_band_rms, LONG_BAND_EDGES,
    NUM_BANDS, NUM_SHORT_BANDS, SHORT_BAND_EDGES,
};
use crate::dsp::spatial::{
    decode_spatial_stereo, encode_spatial_stereo, itd_phase_lock_bin, restore_hf_fine_structure,
    BandSpatialParams,
};
use crate::dsp::transform::{float_imdct_overlap_add, float_mdct_frame, WindowShape};
use crate::entropy::lz_solid::{solid_compress_multistream, solid_decompress_multistream};
use crate::entropy::rans::{emit_residual_band_subhdr, read_residual_band_subhdr};
use crate::format::{
    crc32, read_varint, write_varint, zigzag_decode, zigzag_encode, BitReader, BitWriter,
    ClusterEntry, CodecMode, QaaHeader, QuaAudioError, SamplePrecision, DEFAULT_CLUSTER_FRAMES,
    FORMAT_VERSION, FRAME_SAMPLES, SHORT_BLOCKS_PER_FRAME, SHORT_SAMPLES,
};

pub(crate) const LOSSY_CLUSTER_ZERO: u32 = 0x01;
const DEAD_ZONE: f32 = 0.42;

#[derive(Clone, Default)]
pub(crate) struct LossyClusterParts {
    pub flags: u32,
    pub ctrl: Vec<u8>,
    pub quot: Vec<u8>,
    pub micro: Vec<u8>,
    pub rem: Vec<u8>,
}

#[derive(Clone)]
pub(crate) struct AnalyzedLossyTrack {
    pub channels: usize,
    pub sample_rate: u32,
    pub precision: SamplePrecision,
    pub total_samples: u64,
    pub lead_silent: usize,
    pub trail_silent: usize,
    pub num_frames: usize,
    pub shapes: Vec<WindowShape>,
    pub frame_silent: Vec<bool>,
    /// `spectra[frame][ch]` of length 1024 (already converted to Spatial M/S on ch 0, 1)
    pub spectra: Vec<Vec<[f32; FRAME_SAMPLES]>>,
    /// Per-frame, per-channel band RMS (`u8` in 0.5 dB steps):
    /// Long/Bridge frames have 32 bands; ShortEight frames have `8 * 16 = 128` sub-bands.
    pub band_rms_q: Vec<Vec<Vec<u8>>>,
    pub band_tonality: Vec<Vec<Vec<u8>>>,
    /// Stereo spatial params for ch pair `(0, 1)` (`32` for Long, `128` for ShortEight)
    pub spatial_params: Vec<Vec<BandSpatialParams>>,
}

pub(crate) fn analyze_lossy_track(
    interleaved_f32: &[f32],
    channels: u8,
    sample_rate: u32,
    precision: SamplePrecision,
) -> Result<AnalyzedLossyTrack, QuaAudioError> {
    let ch = channels as usize;
    if ch == 0 || ch > 8 {
        return Err(QuaAudioError::Unsupported(format!(
            "unsupported channel count {ch}"
        )));
    }
    if interleaved_f32.len() % ch != 0 {
        return Err(QuaAudioError::InvalidFormat(
            "interleaved_f32 length not divisible by channels".into(),
        ));
    }
    let total = interleaved_f32.len() / ch;
    let silence_thresh = 1.5e-5f32; // ~ -96.5 dBFS

    let mut lead = 0usize;
    while lead < total {
        let base = lead * ch;
        if interleaved_f32[base..base + ch]
            .iter()
            .any(|&v| v.abs() > silence_thresh)
        {
            break;
        }
        lead += 1;
    }

    let mut trail = 0usize;
    if lead < total {
        while trail < total - lead {
            let idx = total - 1 - trail;
            let base = idx * ch;
            if interleaved_f32[base..base + ch]
                .iter()
                .any(|&v| v.abs() > silence_thresh)
            {
                break;
            }
            trail += 1;
        }
    }

    let active_samples = total - lead - trail;
    if active_samples == 0 {
        return Ok(AnalyzedLossyTrack {
            channels: ch,
            sample_rate,
            precision,
            total_samples: total as u64,
            lead_silent: lead,
            trail_silent: trail,
            num_frames: 0,
            shapes: Vec::new(),
            frame_silent: Vec::new(),
            spectra: Vec::new(),
            band_rms_q: Vec::new(),
            band_tonality: Vec::new(),
            spatial_params: Vec::new(),
        });
    }

    let num_blocks = (active_samples + FRAME_SAMPLES - 1) / FRAME_SAMPLES;
    let num_frames = num_blocks + 1;
    let padded_len = (num_frames + 1) * FRAME_SAMPLES;

    let mut chan_pcm = vec![vec![0.0f32; padded_len]; ch];
    for i in 0..active_samples {
        let src_base = (lead + i) * ch;
        for c in 0..ch {
            chan_pcm[c][FRAME_SAMPLES + i] = interleaved_f32[src_base + c].clamp(-1.5, 1.5);
        }
    }

    let mut wants_short = vec![false; num_frames];
    let mut frame_silent = vec![false; num_frames];
    for f in 0..num_frames {
        let start = f * FRAME_SAMPLES;
        let end = start + 2 * FRAME_SAMPLES;
        let mut peak = 0.0f32;
        let mut transient = false;
        for c in 0..ch {
            let win = &chan_pcm[c][start..end];
            for &v in win {
                if v.abs() > peak {
                    peak = v.abs();
                }
            }
            if detect_transient_in_lookahead(win) {
                transient = true;
            }
        }
        if peak <= silence_thresh {
            frame_silent[f] = true;
        } else if transient {
            wants_short[f] = true;
        }
    }

    let shapes = plan_window_shapes(num_frames, &wants_short);

    let mut spectra = vec![vec![[0.0f32; FRAME_SAMPLES]; ch]; num_frames];
    let mut band_rms_q = vec![vec![Vec::new(); ch]; num_frames];
    let mut band_tonality = vec![vec![Vec::new(); ch]; num_frames];
    let mut spatial_params = vec![Vec::new(); num_frames];

    for f in 0..num_frames {
        if frame_silent[f] {
            continue;
        }
        let shape = shapes[f];
        let start = f * FRAME_SAMPLES;
        let end = start + 2 * FRAME_SAMPLES;
        for c in 0..ch {
            float_mdct_frame(&chan_pcm[c][start..end], shape, &mut spectra[f][c]);
        }

        if ch >= 2 {
            let (left_slice, right_slice) = spectra[f].split_at_mut(1);
            let left = &mut left_slice[0];
            let right = &mut right_slice[0];
            if shape == WindowShape::ShortEight {
                let mut sp = Vec::with_capacity(SHORT_BLOCKS_PER_FRAME * NUM_SHORT_BANDS);
                for sb in 0..SHORT_BLOCKS_PER_FRAME {
                    let lo = sb * SHORT_SAMPLES;
                    let hi = lo + SHORT_SAMPLES;
                    sp.extend(encode_spatial_stereo(
                        &mut left[lo..hi],
                        &mut right[lo..hi],
                        &SHORT_BAND_EDGES,
                        sample_rate,
                    ));
                }
                spatial_params[f] = sp;
            } else {
                spatial_params[f] =
                    encode_spatial_stereo(left, right, &LONG_BAND_EDGES, sample_rate);
            }
        }

        for c in 0..ch {
            let spec = &spectra[f][c];
            if shape == WindowShape::ShortEight {
                let mut rms_vec = Vec::with_capacity(SHORT_BLOCKS_PER_FRAME * NUM_SHORT_BANDS);
                let mut ton_vec = Vec::with_capacity(SHORT_BLOCKS_PER_FRAME * NUM_SHORT_BANDS);
                for sb in 0..SHORT_BLOCKS_PER_FRAME {
                    let sub = &spec[sb * SHORT_SAMPLES..(sb + 1) * SHORT_SAMPLES];
                    let mut sub_rms = [0u8; NUM_SHORT_BANDS];
                    let mut sub_ton = [0u8; NUM_SHORT_BANDS];
                    for b in 0..NUM_SHORT_BANDS {
                        let bs = SHORT_BAND_EDGES[b];
                        let be = SHORT_BAND_EDGES[b + 1];
                        let bins = &sub[bs..be];
                        let rms = (bins.iter().map(|&x| x * x).sum::<f32>()
                            / (bins.len().max(1) as f32))
                            .sqrt();
                        sub_rms[b] = quantize_band_rms(rms);
                        sub_ton[b] = compute_band_tonality(bins);
                    }
                    rms_vec.extend_from_slice(&sub_rms);
                    ton_vec.extend_from_slice(&sub_ton);
                }
                band_rms_q[f][c] = rms_vec;
                band_tonality[f][c] = ton_vec;
            } else {
                let mut rms_vec = vec![0u8; NUM_BANDS];
                let mut ton_vec = vec![0u8; NUM_BANDS];
                for b in 0..NUM_BANDS {
                    let bs = LONG_BAND_EDGES[b];
                    let be = LONG_BAND_EDGES[b + 1];
                    let bins = &spec[bs..be];
                    let rms = (bins.iter().map(|&x| x * x).sum::<f32>()
                        / (bins.len().max(1) as f32))
                        .sqrt();
                    rms_vec[b] = quantize_band_rms(rms);
                    ton_vec[b] = compute_band_tonality(bins);
                }
                band_rms_q[f][c] = rms_vec;
                band_tonality[f][c] = ton_vec;
            }
        }
    }

    Ok(AnalyzedLossyTrack {
        channels: ch,
        sample_rate,
        precision,
        total_samples: total as u64,
        lead_silent: lead,
        trail_silent: trail,
        num_frames,
        shapes,
        frame_silent,
        spectra,
        band_rms_q,
        band_tonality,
        spatial_params,
    })
}

/// Encode analyzed lossy cluster `[f_start .. f_end)` at a given global VBR step `global_q_db`
/// into homogeneous `(ctrl, quot, micro, rem)` sub-streams.
pub(crate) fn pack_lossy_cluster_parts(
    track: &AnalyzedLossyTrack,
    f_start: usize,
    f_end: usize,
    global_q_db: f32,
    codebook: Option<&[[u8; NUM_BANDS]]>,
) -> LossyClusterParts {
    let count = f_end - f_start;
    if (f_start..f_end).all(|f| track.frame_silent[f]) {
        return LossyClusterParts {
            flags: LOSSY_CLUSTER_ZERO,
            ..Default::default()
        };
    }

    let ch = track.channels;
    let mut parts = LossyClusterParts::default();
    let mut rem_writer = BitWriter::with_capacity(count * ch * 32);

    let q_code = (global_q_db * 4.0).round().clamp(-400.0, 400.0) as i16;
    parts.ctrl.extend_from_slice(&q_code.to_le_bytes());
    let actual_global_db = (q_code as f32) * 0.25;
    write_varint(&mut parts.ctrl, count as u64);

    let itd_long_bin = itd_phase_lock_bin(FRAME_SAMPLES, track.sample_rate);
    let itd_short_bin = itd_phase_lock_bin(SHORT_SAMPLES, track.sample_rate);

    // Cluster-scoped temporal states (mirrored bit-for-bit in decode_lossy_cluster_from_parts)
    let mut prev_rms = vec![[0u8; NUM_BANDS]; ch];
    let mut prev_ton = vec![[0u8; NUM_BANDS]; ch];
    let mut prev_alpha = [0i8; NUM_BANDS];
    let mut prev_ortho = [0u8; NUM_BANDS];
    let mut post_mask_long = vec![[-120.0f32; NUM_BANDS]; ch];
    let mut post_mask_short = vec![[-120.0f32; NUM_SHORT_BANDS]; ch];
    let mut zz_tmp = Vec::with_capacity(128);

    for f in f_start..f_end {
        if track.frame_silent[f] {
            parts.ctrl.push(1);
            for c in 0..ch {
                prev_rms[c] = [0u8; NUM_BANDS];
                prev_ton[c] = [0u8; NUM_BANDS];
                post_mask_long[c] = [-120.0f32; NUM_BANDS];
                post_mask_short[c] = [-120.0f32; NUM_SHORT_BANDS];
            }
            prev_alpha = [0i8; NUM_BANDS];
            prev_ortho = [0u8; NUM_BANDS];
            continue;
        }
        let shape = track.shapes[f];
        let hdr = (shape as u8) << 1;
        parts.ctrl.push(hdr);

        // Stereo spatial parameters (if ch >= 2)
        if ch >= 2 {
            let sp = &track.spatial_params[f];
            if shape == WindowShape::ShortEight {
                prev_alpha = [0i8; NUM_BANDS];
                prev_ortho = [0u8; NUM_BANDS];
                for sb in 0..SHORT_BLOCKS_PER_FRAME {
                    for b in 0..NUM_SHORT_BANDS {
                        if SHORT_BAND_EDGES[b] < itd_short_bin {
                            continue;
                        }
                        let p = sp[sb * NUM_SHORT_BANDS + b];
                        parts.ctrl.push(zigzag_encode(p.alpha_q as i32) as u8);
                        parts.ctrl.push(p.ortho_rms_q);
                    }
                }
            } else {
                for b in 0..NUM_BANDS {
                    if LONG_BAND_EDGES[b] < itd_long_bin {
                        continue;
                    }
                    let p = sp[b];
                    let da = (p.alpha_q as i32) - (prev_alpha[b] as i32);
                    let do_q = (p.ortho_rms_q as i32) - (prev_ortho[b] as i32);
                    write_varint(&mut parts.ctrl, zigzag_encode(da) as u64);
                    write_varint(&mut parts.ctrl, zigzag_encode(do_q) as u64);
                    prev_alpha[b] = p.alpha_q;
                    prev_ortho[b] = p.ortho_rms_q;
                }
            }
        }

        for c in 0..ch {
            let spec = &track.spectra[f][c];
            let rms_q = &track.band_rms_q[f][c];
            let ton_q = &track.band_tonality[f][c];
            let is_side = ch >= 2 && c == 1;
            let side_penalty = if is_side { 2.0f32 } else { 0.0f32 };

            if shape == WindowShape::ShortEight {
                let mut last_r = 0i32;
                for &r in rms_q {
                    write_varint(&mut parts.ctrl, zigzag_encode((r as i32) - last_r) as u64);
                    last_r = r as i32;
                }
                for pair in ton_q.chunks(2) {
                    let a = pair[0] & 0x07;
                    let b = if pair.len() > 1 { pair[1] & 0x07 } else { 0 };
                    parts.ctrl.push(a | (b << 4));
                }
                prev_rms[c] = [0u8; NUM_BANDS];
                prev_ton[c] = [0u8; NUM_BANDS];
                post_mask_long[c] = [-120.0f32; NUM_BANDS];

                for sb in 0..SHORT_BLOCKS_PER_FRAME {
                    let sub_rms = &rms_q[sb * NUM_SHORT_BANDS..(sb + 1) * NUM_SHORT_BANDS];
                    let sub_ton = &ton_q[sb * NUM_SHORT_BANDS..(sb + 1) * NUM_SHORT_BANDS];
                    let mut msk_db = compute_perceptual_step_offsets_temporal_db(
                        &SHORT_BAND_EDGES,
                        sub_rms,
                        sub_ton,
                        track.sample_rate,
                        SHORT_SAMPLES,
                        &mut post_mask_short[c],
                        1.5,
                    );
                    for m in &mut msk_db {
                        *m += side_penalty;
                    }

                    let sub_spec = &spec[sb * SHORT_SAMPLES..(sb + 1) * SHORT_SAMPLES];
                    let mut band_nz_mask = 0u16;
                    let mut q_bands: [Vec<u32>; NUM_SHORT_BANDS] = Default::default();
                    for b in 0..NUM_SHORT_BANDS {
                        if sub_rms[b] == 0 {
                            continue;
                        }
                        let rms = dequantize_band_rms(sub_rms[b]);
                        let step_db = actual_global_db + msk_db[b];
                        let step = (rms * 10.0f32.powf(step_db * 0.05)).max(1e-6);
                        let inv_step = 1.0 / step;
                        let bs = SHORT_BAND_EDGES[b];
                        let be = SHORT_BAND_EDGES[b + 1];
                        zz_tmp.clear();
                        let mut any_nz = false;
                        for &v in &sub_spec[bs..be] {
                            let mag = v.abs() * inv_step;
                            let qi = if mag <= DEAD_ZONE {
                                0i32
                            } else {
                                let mag_q = (mag - DEAD_ZONE + 0.5).floor().min(32767.0) as i32;
                                if v < 0.0 {
                                    -mag_q
                                } else {
                                    mag_q
                                }
                            };
                            if qi != 0 {
                                any_nz = true;
                            }
                            zz_tmp.push(zigzag_encode(qi));
                        }
                        if any_nz {
                            band_nz_mask |= 1u16 << b;
                            q_bands[b] = zz_tmp.clone();
                        }
                    }
                    parts.ctrl.extend_from_slice(&band_nz_mask.to_le_bytes());
                    for b in 0..NUM_SHORT_BANDS {
                        if (band_nz_mask & (1u16 << b)) == 0 {
                            continue;
                        }
                        emit_residual_band_subhdr(
                            &q_bands[b],
                            &mut parts.ctrl,
                            &mut parts.quot,
                            &mut parts.micro,
                            &mut rem_writer,
                        );
                    }
                }
            } else {
                // Long / Bridge 32-band envelope coding (temporal delta OR bank VQ codebook)
                let mut use_vq = None;
                let temporal_cost: u32 = (0..NUM_BANDS)
                    .map(|b| (rms_q[b] as i32 - prev_rms[c][b] as i32).unsigned_abs())
                    .sum();
                if let Some(cb) = codebook {
                    let mut best_id = 0usize;
                    let mut best_dist = u32::MAX;
                    for (id, cent) in cb.iter().enumerate() {
                        let dist: u32 = (0..NUM_BANDS)
                            .map(|b| (rms_q[b] as i32 - cent[b] as i32).unsigned_abs())
                            .sum();
                        if dist < best_dist {
                            best_dist = dist;
                            best_id = id;
                        }
                    }
                    if best_dist + 4 < temporal_cost {
                        use_vq = Some(best_id as u8);
                    }
                }

                if let Some(vq_idx) = use_vq {
                    parts.ctrl.push(1); // Bank VQ Codebook + delta
                    parts.ctrl.push(vq_idx);
                    let cent = &codebook.unwrap()[vq_idx as usize];
                    for b in 0..NUM_BANDS {
                        let d = (rms_q[b] as i32) - (cent[b] as i32);
                        write_varint(&mut parts.ctrl, zigzag_encode(d) as u64);
                    }
                } else {
                    parts.ctrl.push(0); // Temporal/inter-band delta
                    for b in 0..NUM_BANDS {
                        let pred = if prev_rms[c][b] != 0 {
                            prev_rms[c][b] as i32
                        } else if b > 0 {
                            rms_q[b - 1] as i32
                        } else {
                            0
                        };
                        let d = (rms_q[b] as i32) - pred;
                        write_varint(&mut parts.ctrl, zigzag_encode(d) as u64);
                    }
                }
                prev_rms[c].copy_from_slice(rms_q);

                // Inter-frame delta tonality coding (omitting Side bands >= itd_long_bin)
                let mut eff_ton = [0u8; NUM_BANDS];
                for b in 0..NUM_BANDS {
                    if is_side && LONG_BAND_EDGES[b] >= itd_long_bin {
                        prev_ton[c][b] = 0;
                        eff_ton[b] = 0;
                    } else {
                        let t = ton_q[b] & 0x07;
                        let dt = (t as i32) - (prev_ton[c][b] as i32);
                        write_varint(&mut parts.ctrl, zigzag_encode(dt) as u64);
                        prev_ton[c][b] = t;
                        eff_ton[b] = t;
                    }
                }

                let mut msk_db = compute_perceptual_step_offsets_temporal_db(
                    &LONG_BAND_EDGES,
                    rms_q,
                    &eff_ton,
                    track.sample_rate,
                    FRAME_SAMPLES,
                    &mut post_mask_long[c],
                    7.5,
                );
                for (b, m) in msk_db.iter_mut().enumerate() {
                    if is_side && LONG_BAND_EDGES[b] >= itd_long_bin {
                        *m += side_penalty + 2.5;
                    }
                }

                let mut band_nz_mask = 0u32;
                let mut q_bands: [Vec<u32>; NUM_BANDS] = Default::default();
                for b in 0..NUM_BANDS {
                    if rms_q[b] == 0 {
                        continue;
                    }
                    let rms = dequantize_band_rms(rms_q[b]);
                    let step_db = actual_global_db + msk_db[b];
                    let step = (rms * 10.0f32.powf(step_db * 0.05)).max(1e-6);
                    let inv_step = 1.0 / step;
                    let bs = LONG_BAND_EDGES[b];
                    let be = LONG_BAND_EDGES[b + 1];
                    zz_tmp.clear();
                    let mut any_nz = false;
                    for &v in &spec[bs..be] {
                        let mag = v.abs() * inv_step;
                        let qi = if mag <= DEAD_ZONE {
                            0i32
                        } else {
                            let mag_q = (mag - DEAD_ZONE + 0.5).floor().min(32767.0) as i32;
                            if v < 0.0 {
                                -mag_q
                            } else {
                                mag_q
                            }
                        };
                        if qi != 0 {
                            any_nz = true;
                        }
                        zz_tmp.push(zigzag_encode(qi));
                    }
                    if any_nz {
                        band_nz_mask |= 1u32 << b;
                        q_bands[b] = zz_tmp.clone();
                    }
                }

                parts.ctrl.extend_from_slice(&band_nz_mask.to_le_bytes());
                for b in 0..NUM_BANDS {
                    if (band_nz_mask & (1u32 << b)) == 0 {
                        continue;
                    }
                    emit_residual_band_subhdr(
                        &q_bands[b],
                        &mut parts.ctrl,
                        &mut parts.quot,
                        &mut parts.micro,
                        &mut rem_writer,
                    );
                }
            }
        }
    }

    parts.rem = rem_writer.finish();
    parts
}

/// Solve optimal global VBR `global_q_db` to match `target_ratio` (`raw_pcm_bytes / target_ratio`).
pub(crate) fn solve_vbr_global_q_db(
    track: &AnalyzedLossyTrack,
    target_ratio: f32,
    solid_clusters: bool,
    codebook: Option<&[[u8; NUM_BANDS]]>,
) -> f32 {
    if track.num_frames == 0 {
        return 0.0;
    }
    let bytes_per_sample = track.precision.bytes_per_sample().max(2);
    let raw_bytes = (track.total_samples as usize)
        .saturating_mul(track.channels)
        .saturating_mul(bytes_per_sample)
        .max(256);
    let header_overhead = QaaHeader::FIXED_LEN + 24;
    let target_bytes = ((raw_bytes as f64) / (target_ratio.max(1.05) as f64)).round() as usize;
    let payload_budget = target_bytes.saturating_sub(header_overhead).max(64);

    let cluster_frames = DEFAULT_CLUSTER_FRAMES;
    let num_clusters = (track.num_frames + cluster_frames - 1) / cluster_frames;
    let step_c = (num_clusters / 4).max(1);
    let sample_indices: Vec<usize> = (0..num_clusters).step_by(step_c).collect();

    let eval_size = |q_db: f32| -> usize {
        let mut sampled_bytes = 0usize;
        let mut sampled_frames = 0usize;
        for &c_idx in &sample_indices {
            let fs = c_idx * cluster_frames;
            let fe = (fs + cluster_frames).min(track.num_frames);
            sampled_frames += fe - fs;
            let parts = pack_lossy_cluster_parts(track, fs, fe, q_db, codebook);
            if (parts.flags & LOSSY_CLUSTER_ZERO) != 0 {
                sampled_bytes += 20;
            } else {
                let comp = solid_compress_multistream(
                    &[&parts.ctrl, &parts.quot, &parts.micro],
                    if solid_clusters { 65_536 } else { 4096 },
                );
                sampled_bytes += 24 + comp.len() + parts.rem.len();
            }
        }
        if sampled_frames == 0 {
            0
        } else {
            (sampled_bytes * track.num_frames) / sampled_frames
        }
    };

    let mut lo = -36.0f32;
    let mut hi = 52.0f32;
    for _ in 0..11 {
        let mid = 0.5 * (lo + hi);
        let est = eval_size(mid);
        if est > payload_budget {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

pub fn encode_lossy_vbr_qaa(
    interleaved_f32: &[f32],
    channels: u8,
    sample_rate: u32,
    precision: SamplePrecision,
    target_ratio: f32,
    solid_clusters: bool,
) -> Result<Vec<u8>, QuaAudioError> {
    let ratio = target_ratio.clamp(1.2, 64.0);
    let track = analyze_lossy_track(interleaved_f32, channels, sample_rate, precision)?;
    let q_db = solve_vbr_global_q_db(&track, ratio, solid_clusters, None);

    let cluster_frames = DEFAULT_CLUSTER_FRAMES;
    let num_clusters = if track.num_frames == 0 {
        0
    } else {
        (track.num_frames + cluster_frames - 1) / cluster_frames
    };

    let mut entries = Vec::with_capacity(num_clusters);
    let mut payloads = Vec::with_capacity(num_clusters);
    let window = if solid_clusters { 262_144 } else { 4096 };

    for c_idx in 0..num_clusters {
        let fs = c_idx * cluster_frames;
        let fe = (fs + cluster_frames).min(track.num_frames);
        let parts = pack_lossy_cluster_parts(&track, fs, fe, q_db, None);
        let payload = if (parts.flags & LOSSY_CLUSTER_ZERO) != 0 {
            Vec::new()
        } else {
            let comp =
                solid_compress_multistream(&[&parts.ctrl, &parts.quot, &parts.micro], window);
            let mut p = Vec::with_capacity(comp.len() + parts.rem.len() + 10);
            write_varint(&mut p, comp.len() as u64);
            p.extend_from_slice(&comp);
            write_varint(&mut p, parts.rem.len() as u64);
            p.extend_from_slice(&parts.rem);
            p
        };
        entries.push(ClusterEntry {
            sample_offset: (fs * FRAME_SAMPLES) as u64,
            sample_count: ((fe - fs) * FRAME_SAMPLES) as u32,
            compressed_size: payload.len() as u32,
            flags: parts.flags,
        });
        payloads.push(payload);
    }

    let mut payload_concat = Vec::new();
    payload_concat.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for e in &entries {
        payload_concat.extend_from_slice(&e.sample_offset.to_le_bytes());
        payload_concat.extend_from_slice(&e.sample_count.to_le_bytes());
        payload_concat.extend_from_slice(&e.compressed_size.to_le_bytes());
        payload_concat.extend_from_slice(&e.flags.to_le_bytes());
    }
    for p in &payloads {
        payload_concat.extend_from_slice(p);
    }

    let payload_crc = crc32(&payload_concat);
    let header = QaaHeader {
        version: FORMAT_VERSION,
        mode: CodecMode::LossyVbr {
            target_ratio_x100: (ratio * 100.0).round() as u32,
        },
        solid_clusters,
        precision,
        channels,
        sample_rate,
        total_samples: track.total_samples,
        leading_silent_samples: track.lead_silent as u64,
        trailing_silent_samples: track.trail_silent as u64,
        cluster_frames: cluster_frames as u16,
        audio_crc32: payload_crc,
    };

    let mut out = Vec::with_capacity(QaaHeader::FIXED_LEN + payload_concat.len());
    header.encode(&mut out);
    out.extend_from_slice(&payload_concat);
    Ok(out)
}

pub fn decode_lossy_vbr_qaa(bytes: &[u8], header: &QaaHeader) -> Result<Vec<f32>, QuaAudioError> {
    let ch = header.channels as usize;
    let total_samples = header.total_samples as usize;
    if bytes.len() < QaaHeader::FIXED_LEN + 4 {
        return Err(QuaAudioError::InvalidFormat(
            "truncated lossy QAA1 stream".into(),
        ));
    }

    let payload_slice = &bytes[QaaHeader::FIXED_LEN..];
    if crc32(payload_slice) != header.audio_crc32 {
        return Err(QuaAudioError::CorruptedStream(
            "lossy payload CRC-32 mismatch".into(),
        ));
    }

    let active_samples = header.active_samples() as usize;
    if active_samples == 0 {
        return Ok(vec![0.0f32; total_samples * ch]);
    }

    let mut pos = QaaHeader::FIXED_LEN;
    let num_clusters = u32::from_le_bytes(bytes[pos..pos + 4].try_into().unwrap()) as usize;
    pos += 4;
    if pos + num_clusters * 20 > bytes.len() {
        return Err(QuaAudioError::InvalidFormat(
            "truncated lossy cluster directory".into(),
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

    let num_blocks = (active_samples + FRAME_SAMPLES - 1) / FRAME_SAMPLES;
    let total_frames = num_blocks + 1;
    let ola_len = (total_frames + 1) * FRAME_SAMPLES;
    let mut ola = vec![vec![0.0f32; ola_len]; ch];
    let mut frame_cursor = 0usize;

    for entry in &entries {
        let c_len = entry.compressed_size as usize;
        if pos + c_len > bytes.len() {
            return Err(QuaAudioError::CorruptedStream(
                "truncated lossy cluster payload".into(),
            ));
        }
        let payload = &bytes[pos..pos + c_len];
        pos += c_len;

        let frames_in_cluster = (entry.sample_count as usize) / FRAME_SAMPLES;
        if (entry.flags & LOSSY_CLUSTER_ZERO) != 0 {
            frame_cursor += frames_in_cluster;
            continue;
        }

        let mut p = 0usize;
        let comp_len = read_varint(payload, &mut p)? as usize;
        if p + comp_len > payload.len() {
            return Err(QuaAudioError::CorruptedStream(
                "truncated lossy multistream block".into(),
            ));
        }
        let mut cpos = 0usize;
        let streams = solid_decompress_multistream(&payload[p..p + comp_len], &mut cpos, 3)?;
        p += comp_len;

        let rem_len = read_varint(payload, &mut p)? as usize;
        if p + rem_len > payload.len() {
            return Err(QuaAudioError::CorruptedStream(
                "truncated lossy remainder stream".into(),
            ));
        }
        let rem_bytes = &payload[p..p + rem_len];

        decode_lossy_cluster_from_parts(
            &streams[0],
            &streams[1],
            &streams[2],
            rem_bytes,
            ch,
            header.sample_rate,
            frame_cursor,
            None,
            &mut ola,
        )?;
        frame_cursor += frames_in_cluster;
    }

    let lead = header.leading_silent_samples as usize;
    let mut out = vec![0.0f32; total_samples * ch];
    for i in 0..active_samples {
        let dst_base = (lead + i) * ch;
        for c in 0..ch {
            out[dst_base + c] = ola[c][FRAME_SAMPLES + i].clamp(-1.0, 1.0);
        }
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn decode_lossy_cluster_from_parts(
    ctrl: &[u8],
    quot: &[u8],
    micro: &[u8],
    rem_bytes: &[u8],
    ch: usize,
    sample_rate: u32,
    base_frame_idx: usize,
    codebook: Option<&[[u8; NUM_BANDS]]>,
    ola: &mut [Vec<f32>],
) -> Result<usize, QuaAudioError> {
    decode_lossy_cluster_with_offset(
        ctrl,
        quot,
        micro,
        rem_bytes,
        ch,
        sample_rate,
        base_frame_idx,
        0,
        codebook,
        ola,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn decode_lossy_cluster_with_offset(
    ctrl: &[u8],
    quot: &[u8],
    micro: &[u8],
    rem_bytes: &[u8],
    ch: usize,
    sample_rate: u32,
    base_frame_idx: usize,
    ola_window_start_frame: usize,
    codebook: Option<&[[u8; NUM_BANDS]]>,
    ola: &mut [Vec<f32>],
) -> Result<usize, QuaAudioError> {
    if ctrl.len() < 3 {
        return Err(QuaAudioError::CorruptedStream(
            "lossy cluster header too short".into(),
        ));
    }
    let q_code = i16::from_le_bytes([ctrl[0], ctrl[1]]);
    let global_q_db = (q_code as f32) * 0.25;
    let mut cpos = 2usize;
    let mut qpos = 0usize;
    let mut upos = 0usize;
    let count = read_varint(ctrl, &mut cpos)? as usize;
    let mut rem_reader = BitReader::new(rem_bytes);

    let itd_long_bin = itd_phase_lock_bin(FRAME_SAMPLES, sample_rate);
    let itd_short_bin = itd_phase_lock_bin(SHORT_SAMPLES, sample_rate);

    let mut prev_rms = vec![[0u8; NUM_BANDS]; ch];
    let mut prev_ton = vec![[0u8; NUM_BANDS]; ch];
    let mut prev_alpha = [0i8; NUM_BANDS];
    let mut prev_ortho = [0u8; NUM_BANDS];
    let mut post_mask_long = vec![[-120.0f32; NUM_BANDS]; ch];
    let mut post_mask_short = vec![[-120.0f32; NUM_SHORT_BANDS]; ch];
    let mut zz_buf = vec![0u32; 128];

    for rel_f in 0..count {
        let f_idx = base_frame_idx + rel_f;
        if cpos >= ctrl.len() {
            return Err(QuaAudioError::CorruptedStream(
                "EOF reading lossy frame header".into(),
            ));
        }
        let hdr = ctrl[cpos];
        cpos += 1;
        if (hdr & 1) != 0 {
            for c in 0..ch {
                prev_rms[c] = [0u8; NUM_BANDS];
                prev_ton[c] = [0u8; NUM_BANDS];
                post_mask_long[c] = [-120.0f32; NUM_BANDS];
                post_mask_short[c] = [-120.0f32; NUM_SHORT_BANDS];
            }
            prev_alpha = [0i8; NUM_BANDS];
            prev_ortho = [0u8; NUM_BANDS];
            continue;
        }
        let shape = WindowShape::from_u8(hdr >> 1);

        let mut sp_params = Vec::new();
        if ch >= 2 {
            if shape == WindowShape::ShortEight {
                prev_alpha = [0i8; NUM_BANDS];
                prev_ortho = [0u8; NUM_BANDS];
                sp_params.resize(
                    SHORT_BLOCKS_PER_FRAME * NUM_SHORT_BANDS,
                    BandSpatialParams::default(),
                );
                for sb in 0..SHORT_BLOCKS_PER_FRAME {
                    for b in 0..NUM_SHORT_BANDS {
                        if SHORT_BAND_EDGES[b] < itd_short_bin {
                            continue;
                        }
                        if cpos + 2 > ctrl.len() {
                            return Err(QuaAudioError::CorruptedStream(
                                "EOF reading short spatial params".into(),
                            ));
                        }
                        let alpha_q = zigzag_decode(ctrl[cpos] as u32).clamp(-64, 64) as i8;
                        let ortho_rms_q = ctrl[cpos + 1];
                        cpos += 2;
                        sp_params[sb * NUM_SHORT_BANDS + b] = BandSpatialParams {
                            alpha_q,
                            ortho_rms_q,
                        };
                    }
                }
            } else {
                sp_params.resize(NUM_BANDS, BandSpatialParams::default());
                for b in 0..NUM_BANDS {
                    if LONG_BAND_EDGES[b] < itd_long_bin {
                        continue;
                    }
                    let da = zigzag_decode(read_varint(ctrl, &mut cpos)? as u32);
                    let do_q = zigzag_decode(read_varint(ctrl, &mut cpos)? as u32);
                    let alpha_q = ((prev_alpha[b] as i32) + da).clamp(-64, 64) as i8;
                    let ortho_rms_q = ((prev_ortho[b] as i32) + do_q).clamp(0, 255) as u8;
                    prev_alpha[b] = alpha_q;
                    prev_ortho[b] = ortho_rms_q;
                    sp_params[b] = BandSpatialParams {
                        alpha_q,
                        ortho_rms_q,
                    };
                }
            }
        }

        let mut frame_specs = vec![[0.0f32; FRAME_SAMPLES]; ch];
        let mut rng_state = 0xA53C_9E17u32 ^ ((f_idx as u32).wrapping_mul(0x9E37_79B9));

        for c in 0..ch {
            let is_side = ch >= 2 && c == 1;
            let side_penalty = if is_side { 2.0f32 } else { 0.0f32 };

            if shape == WindowShape::ShortEight {
                let total_b = SHORT_BLOCKS_PER_FRAME * NUM_SHORT_BANDS;
                let mut rms_q = vec![0u8; total_b];
                let mut last_r = 0i32;
                for slot in &mut rms_q {
                    let d = zigzag_decode(read_varint(ctrl, &mut cpos)? as u32);
                    last_r = (last_r + d).clamp(0, 255);
                    *slot = last_r as u8;
                }
                if cpos + total_b / 2 > ctrl.len() {
                    return Err(QuaAudioError::CorruptedStream(
                        "EOF reading short tonality".into(),
                    ));
                }
                let mut ton_q = vec![0u8; total_b];
                for i in 0..(total_b / 2) {
                    let packed = ctrl[cpos + i];
                    ton_q[2 * i] = packed & 0x07;
                    ton_q[2 * i + 1] = (packed >> 4) & 0x07;
                }
                cpos += total_b / 2;
                prev_rms[c] = [0u8; NUM_BANDS];
                prev_ton[c] = [0u8; NUM_BANDS];
                post_mask_long[c] = [-120.0f32; NUM_BANDS];

                for sb in 0..SHORT_BLOCKS_PER_FRAME {
                    let sub_rms = &rms_q[sb * NUM_SHORT_BANDS..(sb + 1) * NUM_SHORT_BANDS];
                    let sub_ton = &ton_q[sb * NUM_SHORT_BANDS..(sb + 1) * NUM_SHORT_BANDS];
                    let mut msk_db = compute_perceptual_step_offsets_temporal_db(
                        &SHORT_BAND_EDGES,
                        sub_rms,
                        sub_ton,
                        sample_rate,
                        SHORT_SAMPLES,
                        &mut post_mask_short[c],
                        1.5,
                    );
                    for m in &mut msk_db {
                        *m += side_penalty;
                    }
                    if cpos + 2 > ctrl.len() {
                        return Err(QuaAudioError::CorruptedStream(
                            "EOF reading short nz mask".into(),
                        ));
                    }
                    let nz_mask = u16::from_le_bytes([ctrl[cpos], ctrl[cpos + 1]]);
                    cpos += 2;

                    let sub_spec =
                        &mut frame_specs[c][sb * SHORT_SAMPLES..(sb + 1) * SHORT_SAMPLES];
                    for b in 0..NUM_SHORT_BANDS {
                        if (nz_mask & (1u16 << b)) == 0 || sub_rms[b] == 0 {
                            continue;
                        }
                        let bs = SHORT_BAND_EDGES[b];
                        let be = SHORT_BAND_EDGES[b + 1];
                        let len = be - bs;
                        read_residual_band_subhdr(
                            len,
                            ctrl,
                            &mut cpos,
                            quot,
                            &mut qpos,
                            micro,
                            &mut upos,
                            &mut rem_reader,
                            &mut zz_buf[..len],
                        )?;
                        let rms = dequantize_band_rms(sub_rms[b]);
                        let step = (rms * 10.0f32.powf((global_q_db + msk_db[b]) * 0.05)).max(1e-6);
                        for i in 0..len {
                            let qi = zigzag_decode(zz_buf[i]);
                            if qi != 0 {
                                let mag = (qi.abs() as f32 - 0.5 + DEAD_ZONE) * step;
                                sub_spec[bs + i] = if qi < 0 { -mag } else { mag };
                            }
                        }
                    }

                    if !is_side {
                        restore_hf_fine_structure(
                            sub_spec,
                            &SHORT_BAND_EDGES,
                            sub_rms,
                            sub_ton,
                            true,
                            sample_rate,
                            &mut rng_state,
                        );
                    } else {
                        for b in 0..NUM_SHORT_BANDS {
                            let bs = SHORT_BAND_EDGES[b];
                            let be = SHORT_BAND_EDGES[b + 1];
                            if bs >= itd_short_bin || sub_rms[b] == 0 {
                                continue;
                            }
                            let cur_sq: f32 = sub_spec[bs..be].iter().map(|&v| v * v).sum();
                            if cur_sq > 1e-12 {
                                let tgt = dequantize_band_rms(sub_rms[b]);
                                let tgt_sq = tgt * tgt * ((be - bs) as f32);
                                let g = (tgt_sq / cur_sq).sqrt().clamp(0.5, 2.0);
                                for v in &mut sub_spec[bs..be] {
                                    *v *= g;
                                }
                            }
                        }
                    }
                }
            } else {
                if cpos >= ctrl.len() {
                    return Err(QuaAudioError::CorruptedStream(
                        "EOF reading envelope mode".into(),
                    ));
                }
                let env_mode = ctrl[cpos];
                cpos += 1;
                let mut rms_q = [0u8; NUM_BANDS];
                if env_mode == 1 {
                    let cb = codebook.ok_or_else(|| {
                        QuaAudioError::CorruptedStream(
                            "VQ envelope referenced without bank codebook".into(),
                        )
                    })?;
                    if cpos >= ctrl.len() {
                        return Err(QuaAudioError::CorruptedStream("EOF reading VQ idx".into()));
                    }
                    let vq_idx = ctrl[cpos] as usize;
                    cpos += 1;
                    for b in 0..NUM_BANDS {
                        let d = zigzag_decode(read_varint(ctrl, &mut cpos)? as u32);
                        rms_q[b] = (cb[vq_idx][b] as i32 + d).clamp(0, 255) as u8;
                    }
                } else {
                    for b in 0..NUM_BANDS {
                        let pred = if prev_rms[c][b] != 0 {
                            prev_rms[c][b] as i32
                        } else if b > 0 {
                            rms_q[b - 1] as i32
                        } else {
                            0
                        };
                        let d = zigzag_decode(read_varint(ctrl, &mut cpos)? as u32);
                        rms_q[b] = (pred + d).clamp(0, 255) as u8;
                    }
                }
                prev_rms[c] = rms_q;

                let mut eff_ton = [0u8; NUM_BANDS];
                for b in 0..NUM_BANDS {
                    if is_side && LONG_BAND_EDGES[b] >= itd_long_bin {
                        prev_ton[c][b] = 0;
                        eff_ton[b] = 0;
                    } else {
                        let dt = zigzag_decode(read_varint(ctrl, &mut cpos)? as u32);
                        let t = ((prev_ton[c][b] as i32) + dt).clamp(0, 7) as u8;
                        prev_ton[c][b] = t;
                        eff_ton[b] = t;
                    }
                }

                let mut msk_db = compute_perceptual_step_offsets_temporal_db(
                    &LONG_BAND_EDGES,
                    &rms_q,
                    &eff_ton,
                    sample_rate,
                    FRAME_SAMPLES,
                    &mut post_mask_long[c],
                    7.5,
                );
                for (b, m) in msk_db.iter_mut().enumerate() {
                    if is_side && LONG_BAND_EDGES[b] >= itd_long_bin {
                        *m += side_penalty + 2.5;
                    }
                }

                if cpos + 4 > ctrl.len() {
                    return Err(QuaAudioError::CorruptedStream(
                        "EOF reading long nz mask".into(),
                    ));
                }
                let nz_mask = u32::from_le_bytes(ctrl[cpos..cpos + 4].try_into().unwrap());
                cpos += 4;

                let spec = &mut frame_specs[c];
                for b in 0..NUM_BANDS {
                    if (nz_mask & (1u32 << b)) == 0 || rms_q[b] == 0 {
                        continue;
                    }
                    let bs = LONG_BAND_EDGES[b];
                    let be = LONG_BAND_EDGES[b + 1];
                    let len = be - bs;
                    read_residual_band_subhdr(
                        len,
                        ctrl,
                        &mut cpos,
                        quot,
                        &mut qpos,
                        micro,
                        &mut upos,
                        &mut rem_reader,
                        &mut zz_buf[..len],
                    )?;
                    let rms = dequantize_band_rms(rms_q[b]);
                    let step = (rms * 10.0f32.powf((global_q_db + msk_db[b]) * 0.05)).max(1e-6);
                    for i in 0..len {
                        let qi = zigzag_decode(zz_buf[i]);
                        if qi != 0 {
                            let mag = (qi.abs() as f32 - 0.5 + DEAD_ZONE) * step;
                            spec[bs + i] = if qi < 0 { -mag } else { mag };
                        }
                    }
                }

                if !is_side {
                    restore_hf_fine_structure(
                        spec,
                        &LONG_BAND_EDGES,
                        &rms_q,
                        &eff_ton,
                        false,
                        sample_rate,
                        &mut rng_state,
                    );
                } else {
                    for b in 0..NUM_BANDS {
                        let bs = LONG_BAND_EDGES[b];
                        let be = LONG_BAND_EDGES[b + 1];
                        if bs >= itd_long_bin || rms_q[b] == 0 {
                            continue;
                        }
                        let cur_sq: f32 = spec[bs..be].iter().map(|&v| v * v).sum();
                        if cur_sq > 1e-12 {
                            let tgt = dequantize_band_rms(rms_q[b]);
                            let tgt_sq = tgt * tgt * ((be - bs) as f32);
                            let g = (tgt_sq / cur_sq).sqrt().clamp(0.5, 2.0);
                            for v in &mut spec[bs..be] {
                                *v *= g;
                            }
                        }
                    }
                }
            }
        }

        if ch >= 2 {
            let (left_s, right_s) = frame_specs.split_at_mut(1);
            let mid = &mut left_s[0];
            let side = &mut right_s[0];
            if shape == WindowShape::ShortEight {
                for sb in 0..SHORT_BLOCKS_PER_FRAME {
                    let lo = sb * SHORT_SAMPLES;
                    let hi = lo + SHORT_SAMPLES;
                    let sp = &sp_params[sb * NUM_SHORT_BANDS..(sb + 1) * NUM_SHORT_BANDS];
                    decode_spatial_stereo(
                        &mut mid[lo..hi],
                        &mut side[lo..hi],
                        &SHORT_BAND_EDGES,
                        sp,
                        sample_rate,
                        (f_idx * 8 + sb) as u32,
                    );
                }
            } else {
                decode_spatial_stereo(
                    mid,
                    side,
                    &LONG_BAND_EDGES,
                    &sp_params,
                    sample_rate,
                    f_idx as u32,
                );
            }
        }

        let start = f_idx.saturating_sub(ola_window_start_frame) * FRAME_SAMPLES;
        if start + 2 * FRAME_SAMPLES <= ola[0].len() {
            for c in 0..ch {
                float_imdct_overlap_add(
                    &frame_specs[c],
                    shape,
                    &mut ola[c][start..start + 2 * FRAME_SAMPLES],
                );
            }
        }
    }

    Ok(count)
}
