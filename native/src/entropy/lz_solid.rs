//! Cleanroom Sliding-Window Solid Compressor (LZ77 + Repeat-Offset Stride Cache + Multi-Stream rANS).
//! Exploits cross-frame stride repetition in `.qaa` clusters and cross-track redundancy in `.qaab` banks.

use crate::entropy::rans::{
    rans_decode_order0, rans_decode_order1_bucketed, rans_decode_order1_mag8, rans_encode_order0,
    rans_encode_order1_bucketed, rans_encode_order1_mag8,
};
use crate::format::{read_varint, write_varint, BitReader, BitWriter, QuaAudioError};

const HASH_BITS: usize = 16;
const HASH_SIZE: usize = 1 << HASH_BITS;
const MIN_MATCH: usize = 4;
const MAX_CHAIN: usize = 96;

#[inline]
fn hash4(bytes: &[u8], pos: usize) -> usize {
    let v = u32::from_le_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]]);
    ((v.wrapping_mul(0x9E37_79B1)) >> (32 - HASH_BITS)) as usize
}

/// Compress a solid byte buffer choosing strictly the smallest representation among:
/// - `0`: Raw uncompressed (fallback for incompressible tiny blocks)
/// - `1`: Pure Order-1 Bucketed rANS (4 magnitude buckets)
/// - `2`: Lazy Sliding-window LZ77 (3-slot repeat LRU) + Multi-Stream rANS
/// - `3`: Pure Order-1 Logarithmic Mag8 rANS (8 magnitude contexts)
pub fn solid_compress(input: &[u8], max_window: usize) -> Vec<u8> {
    if input.len() < 24 {
        let mut out = Vec::with_capacity(1 + 5 + input.len());
        out.push(0);
        write_varint(&mut out, input.len() as u64);
        out.extend_from_slice(input);
        return out;
    }

    // Candidate 1: Order-1 4-bucket rANS
    let rans_only = {
        let payload = rans_encode_order1_bucketed(input);
        let mut v = Vec::with_capacity(1 + payload.len());
        v.push(1);
        v.extend_from_slice(&payload);
        v
    };

    // Candidate 2: Lazy LZ77 (3-slot repeat LRU) + Multi-Stream rANS
    let lz_rans = compress_lz77_rans(input, max_window.clamp(4096, 1 << 20));

    // Candidate 3: Order-1 8-bucket logarithmic magnitude rANS
    let mag8_only = {
        let payload = rans_encode_order1_mag8(input);
        let mut v = Vec::with_capacity(1 + payload.len());
        v.push(3);
        v.extend_from_slice(&payload);
        v
    };

    let mut best = if lz_rans.len() < rans_only.len() {
        lz_rans
    } else {
        rans_only
    };
    if mag8_only.len() < best.len() {
        best = mag8_only;
    }

    if best.len() >= input.len() + 2 {
        let mut out = Vec::with_capacity(1 + 5 + input.len());
        out.push(0);
        write_varint(&mut out, input.len() as u64);
        out.extend_from_slice(input);
        out
    } else {
        best
    }
}

pub fn solid_decompress(bytes: &[u8], pos: &mut usize) -> Result<Vec<u8>, QuaAudioError> {
    if *pos >= bytes.len() {
        return Err(QuaAudioError::CorruptedStream(
            "EOF reading solid block mode".into(),
        ));
    }
    let mode = bytes[*pos];
    *pos += 1;
    match mode {
        0 => {
            let len = read_varint(bytes, pos)? as usize;
            if *pos + len > bytes.len() {
                return Err(QuaAudioError::CorruptedStream(
                    "truncated raw solid block".into(),
                ));
            }
            let out = bytes[*pos..*pos + len].to_vec();
            *pos += len;
            Ok(out)
        }
        1 => rans_decode_order1_bucketed(bytes, pos),
        2 => decompress_lz77_rans(bytes, pos),
        3 => rans_decode_order1_mag8(bytes, pos),
        _ => Err(QuaAudioError::CorruptedStream(format!(
            "unknown solid block mode {mode}"
        ))),
    }
}

/// Compress multiple homogeneous sub-streams independently using `solid_compress`.
pub fn solid_compress_multistream(streams: &[&[u8]], max_window: usize) -> Vec<u8> {
    let mut out = Vec::new();
    write_varint(&mut out, streams.len() as u64);
    for &s in streams {
        let comp = solid_compress(s, max_window);
        out.extend_from_slice(&comp);
    }
    out
}

/// Inverse of `solid_compress_multistream`.
pub fn solid_decompress_multistream(
    bytes: &[u8],
    pos: &mut usize,
    expected: usize,
) -> Result<Vec<Vec<u8>>, QuaAudioError> {
    let count = read_varint(bytes, pos)? as usize;
    if count != expected {
        return Err(QuaAudioError::CorruptedStream(format!(
            "multistream count mismatch: expected {expected}, got {count}"
        )));
    }
    let mut out = Vec::with_capacity(expected);
    for _ in 0..expected {
        out.push(solid_decompress(bytes, pos)?);
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn find_best_match(
    input: &[u8],
    pos: usize,
    max_window: usize,
    head: &[u32],
    prev: &[u32],
    rep0: usize,
    rep1: usize,
    rep2: usize,
) -> (usize, usize, u8) {
    let n = input.len();
    let max_len = (n - pos).min(65_535);
    let mut best_len = 0usize;
    let mut best_off = 0usize;
    let mut best_rep: u8 = 0; // 0 = new offset, 1 = rep0, 2 = rep1, 3 = rep2

    // Check 3 repeat offsets first (costs 0 offset bits!)
    for (rep_id, rep_dist) in [(1u8, rep0), (2u8, rep1), (3u8, rep2)] {
        if rep_dist > 0 && rep_dist <= pos && rep_dist <= max_window {
            let cand = pos - rep_dist;
            let l = match_length(input, cand, pos, max_len);
            if l >= MIN_MATCH && l > best_len {
                best_len = l;
                best_off = rep_dist;
                best_rep = rep_id;
            }
        }
    }

    // Hash-chain search
    let h = hash4(input, pos);
    let mut cur = head[h];
    let mut steps = 0usize;
    let min_cand = pos.saturating_sub(max_window);

    while cur != u32::MAX && (cur as usize) >= min_cand && steps < MAX_CHAIN {
        let cand = cur as usize;
        if input[cand + best_len.saturating_sub(1)] == input[pos + best_len.saturating_sub(1)]
            && input[cand] == input[pos]
        {
            let l = match_length(input, cand, pos, max_len);
            let dist = pos - cand;
            // Require strictly longer match if replacing a cheap repeat offset with a new offset
            let gain_ok = if best_rep != 0 {
                l > best_len + 1
            } else {
                l > best_len
            };
            if l >= MIN_MATCH && gain_ok && !(l == 4 && dist > 16_384) {
                best_len = l;
                best_off = dist;
                best_rep = 0;
                if best_len >= 258 {
                    break;
                }
            }
        }
        cur = prev[cand];
        steps += 1;
    }

    (best_len, best_off, best_rep)
}

fn compress_lz77_rans(input: &[u8], max_window: usize) -> Vec<u8> {
    let n = input.len();
    let mut head = vec![u32::MAX; HASH_SIZE];
    let mut prev = vec![u32::MAX; n];

    let mut tokens: Vec<u8> = Vec::with_capacity(n / 4);
    let mut extra_lengths: Vec<u8> = Vec::new();
    let mut literals: Vec<u8> = Vec::with_capacity(n / 2);
    let mut offset_codes: Vec<u8> = Vec::with_capacity(n / 8);
    let mut offset_bits = BitWriter::with_capacity(n / 8);

    let mut rep0: usize = 1;
    let mut rep1: usize = 32; // Default 32-band stride
    let mut rep2: usize = 64;
    let mut lit_start = 0usize;
    let mut pos = 0usize;

    while pos + MIN_MATCH <= n {
        let (best_len, best_off, best_rep) =
            find_best_match(input, pos, max_window, &head, &prev, rep0, rep1, rep2);

        let h = hash4(input, pos);
        prev[pos] = head[h];
        head[h] = pos as u32;

        // 1-step lazy match evaluation
        if best_len >= MIN_MATCH && best_len < 32 && pos + 1 + MIN_MATCH <= n {
            let (next_len, _, next_rep) =
                find_best_match(input, pos + 1, max_window, &head, &prev, rep0, rep1, rep2);
            if (next_rep != 0 && best_rep == 0 && next_len >= best_len) || next_len >= best_len + 2
            {
                pos += 1;
                continue;
            }
        }

        if best_len >= MIN_MATCH {
            let lit_len = pos - lit_start;
            literals.extend_from_slice(&input[lit_start..pos]);

            // Token byte layout:
            // bits 0..3: min(lit_len, 7) (3 bits)
            // bits 3..6: min(match_len - 4, 7) (3 bits)
            // bits 6..8: offset_kind (0 = new offset, 1 = rep0, 2 = rep1, 3 = rep2)
            let lit_code = lit_len.min(7) as u8;
            let m_sub = best_len - MIN_MATCH;
            let m_code = m_sub.min(7) as u8;
            let tok = lit_code | (m_code << 3) | (best_rep << 6);
            tokens.push(tok);

            if lit_len >= 7 {
                write_varint(&mut extra_lengths, (lit_len - 7) as u64);
            }
            if m_sub >= 7 {
                write_varint(&mut extra_lengths, (m_sub - 7) as u64);
            }

            match best_rep {
                1 => {}
                2 => {
                    std::mem::swap(&mut rep0, &mut rep1);
                }
                3 => {
                    let d = rep2;
                    rep2 = rep1;
                    rep1 = rep0;
                    rep0 = d;
                }
                _ => {
                    rep2 = rep1;
                    rep1 = rep0;
                    rep0 = best_off;
                    let d = (best_off - 1) as u32;
                    if d < 4 {
                        offset_codes.push(d as u8);
                    } else {
                        let lg = 31 - d.leading_zeros();
                        let extra = lg - 1;
                        let top_bit = (d >> extra) & 1;
                        let code = ((lg << 1) | top_bit) as u8;
                        offset_codes.push(code);
                        offset_bits.write_bits(d & ((1 << extra) - 1), extra);
                    }
                }
            }

            // Insert skipped interior match bytes into hash chain (strictly before pos + best_len!)
            let insert_end = (pos + best_len - 1).min(n.saturating_sub(MIN_MATCH));
            let step_ins = if best_len > 32 { 2 } else { 1 };
            let mut p = pos + 1;
            while p <= insert_end {
                let hh = hash4(input, p);
                prev[p] = head[hh];
                head[hh] = p as u32;
                p += step_ins;
            }

            pos += best_len;
            lit_start = pos;
        } else {
            pos += 1;
        }
    }

    // Trailing literals
    if lit_start < n {
        literals.extend_from_slice(&input[lit_start..n]);
    }

    let tok_enc = rans_encode_order0(&tokens);
    let lit_enc = {
        let mut c0 = Vec::with_capacity(literals.len() + 16);
        c0.push(0);
        c0.extend_from_slice(&rans_encode_order0(&literals));

        let mut c1 = Vec::with_capacity(literals.len() + 16);
        c1.push(1);
        c1.extend_from_slice(&rans_encode_order1_bucketed(&literals));

        let mut c2 = Vec::with_capacity(literals.len() + 32);
        c2.push(2);
        c2.extend_from_slice(&rans_encode_order1_mag8(&literals));

        let mut best = c0;
        if c1.len() < best.len() {
            best = c1;
        }
        if c2.len() < best.len() {
            best = c2;
        }
        best
    };
    let off_enc = rans_encode_order0(&offset_codes);
    let ext_enc = rans_encode_order0(&extra_lengths);
    let raw_off_bits = offset_bits.finish();

    let mut out = Vec::with_capacity(
        16 + tok_enc.len() + lit_enc.len() + off_enc.len() + ext_enc.len() + raw_off_bits.len(),
    );
    out.push(2); // mode 2 = LZ77 + Multi-Stream rANS
    write_varint(&mut out, n as u64);
    out.extend_from_slice(&tok_enc);
    out.extend_from_slice(&lit_enc);
    out.extend_from_slice(&off_enc);
    out.extend_from_slice(&ext_enc);
    write_varint(&mut out, raw_off_bits.len() as u64);
    out.extend_from_slice(&raw_off_bits);
    out
}

fn decompress_lz77_rans(bytes: &[u8], pos: &mut usize) -> Result<Vec<u8>, QuaAudioError> {
    let out_len = read_varint(bytes, pos)? as usize;
    if out_len > 512 * 1024 * 1024 {
        return Err(QuaAudioError::CorruptedStream(
            "solid LZ output exceeds safety limit".into(),
        ));
    }
    let tokens = rans_decode_order0(bytes, pos)?;
    if *pos >= bytes.len() {
        return Err(QuaAudioError::CorruptedStream(
            "EOF reading LZ literal mode".into(),
        ));
    }
    let lit_mode = bytes[*pos];
    *pos += 1;
    let literals = match lit_mode {
        0 => rans_decode_order0(bytes, pos)?,
        1 => rans_decode_order1_bucketed(bytes, pos)?,
        2 => rans_decode_order1_mag8(bytes, pos)?,
        _ => {
            return Err(QuaAudioError::CorruptedStream(format!(
                "unknown LZ literal mode {lit_mode}"
            )));
        }
    };
    let offset_codes = rans_decode_order0(bytes, pos)?;
    let extra_lengths = rans_decode_order0(bytes, pos)?;
    let bits_len = read_varint(bytes, pos)? as usize;
    if *pos + bits_len > bytes.len() {
        return Err(QuaAudioError::CorruptedStream(
            "truncated solid LZ offset bits".into(),
        ));
    }
    let mut off_reader = BitReader::new(&bytes[*pos..*pos + bits_len]);
    *pos += bits_len;

    let mut out = Vec::with_capacity(out_len);
    let mut lit_idx = 0usize;
    let mut off_idx = 0usize;
    let mut ext_pos = 0usize;
    let mut rep0 = 1usize;
    let mut rep1 = 32usize;
    let mut rep2 = 64usize;

    for &tok in &tokens {
        let mut lit_len = (tok & 0x07) as usize;
        let mut m_sub = ((tok >> 3) & 0x07) as usize;
        let off_kind = (tok >> 6) & 0x03;

        if lit_len == 7 {
            lit_len += read_varint(&extra_lengths, &mut ext_pos)? as usize;
        }
        if m_sub == 7 {
            m_sub += read_varint(&extra_lengths, &mut ext_pos)? as usize;
        }
        let match_len = m_sub + MIN_MATCH;

        if lit_idx + lit_len > literals.len() || out.len() + lit_len > out_len {
            return Err(QuaAudioError::CorruptedStream("LZ literal overrun".into()));
        }
        out.extend_from_slice(&literals[lit_idx..lit_idx + lit_len]);
        lit_idx += lit_len;

        let dist = match off_kind {
            1 => rep0,
            2 => {
                std::mem::swap(&mut rep0, &mut rep1);
                rep0
            }
            3 => {
                let d = rep2;
                rep2 = rep1;
                rep1 = rep0;
                rep0 = d;
                d
            }
            _ => {
                if off_idx >= offset_codes.len() {
                    return Err(QuaAudioError::CorruptedStream(
                        "LZ offset code underrun".into(),
                    ));
                }
                let code = offset_codes[off_idx];
                off_idx += 1;
                let d = if code < 4 {
                    code as u32
                } else {
                    let lg = (code >> 1) as u32;
                    let top_bit = (code & 1) as u32;
                    let extra = lg - 1;
                    let low = off_reader.read_bits(extra)?;
                    (1u32 << lg) | (top_bit << extra) | low
                };
                let new_dist = (d as usize) + 1;
                rep2 = rep1;
                rep1 = rep0;
                rep0 = new_dist;
                new_dist
            }
        };

        if dist == 0 || dist > out.len() || out.len() + match_len > out_len {
            return Err(QuaAudioError::CorruptedStream(
                "LZ match distance out of bounds".into(),
            ));
        }

        let start = out.len() - dist;
        for i in 0..match_len {
            let b = out[start + i];
            out.push(b);
        }
    }

    let rem = literals.len().saturating_sub(lit_idx);
    if out.len() + rem != out_len {
        return Err(QuaAudioError::CorruptedStream(
            "LZ decoded size mismatch".into(),
        ));
    }
    out.extend_from_slice(&literals[lit_idx..]);
    Ok(out)
}

#[inline]
fn match_length(buf: &[u8], a: usize, b: usize, max_len: usize) -> usize {
    let mut l = 0usize;
    while l + 8 <= max_len {
        let va = u64::from_ne_bytes(buf[a + l..a + l + 8].try_into().unwrap());
        let vb = u64::from_ne_bytes(buf[b + l..b + l + 8].try_into().unwrap());
        if va != vb {
            let diff = (va ^ vb).to_le();
            return l + (diff.trailing_zeros() as usize / 8);
        }
        l += 8;
    }
    while l < max_len && buf[a + l] == buf[b + l] {
        l += 1;
    }
    l
}
