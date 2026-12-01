//! Cleanroom 32-bit Byte-Renormalized Multi-Context rANS & Golomb-Rice Bitplane Splitter.

use crate::format::{read_varint, write_varint, BitReader, BitWriter, QuaAudioError};

pub const PROB_BITS: u32 = 12;
pub const PROB_SCALE: u32 = 1 << PROB_BITS; // 4096
const RANS_L: u32 = 1 << 23;

#[derive(Clone, Debug)]
pub struct RansModel {
    pub freq: [u16; 256],
    pub cum: [u16; 257],
    lookup: Vec<u8>, // length 4096: slot -> symbol
}

impl RansModel {
    pub fn from_counts(counts: &[u32; 256]) -> Self {
        let total: u64 = counts.iter().map(|&c| c as u64).sum();
        let mut freq = [0u16; 256];

        if total == 0 {
            freq[0] = PROB_SCALE as u16;
            return Self::from_normalized_freq(freq);
        }

        // Check single-symbol degenerate case
        let mut active = 0usize;
        let mut last_sym = 0usize;
        for (i, &c) in counts.iter().enumerate() {
            if c > 0 {
                active += 1;
                last_sym = i;
            }
        }
        if active == 1 {
            freq[last_sym] = PROB_SCALE as u16;
            return Self::from_normalized_freq(freq);
        }

        let mut assigned: i32 = 0;
        for i in 0..256 {
            if counts[i] > 0 {
                let scaled = ((counts[i] as u64 * PROB_SCALE as u64 + total / 2) / total) as u16;
                let f = scaled.max(1);
                freq[i] = f;
                assigned += f as i32;
            }
        }

        let mut diff = PROB_SCALE as i32 - assigned;
        while diff > 0 {
            // Add surplus to the highest-count symbols
            let mut best = 0usize;
            for i in 1..256 {
                if counts[i] > counts[best] {
                    best = i;
                }
            }
            freq[best] += diff as u16;
            diff = 0;
        }
        while diff < 0 {
            // Subtract deficit from symbols with freq > 1 (largest first)
            let mut best = None;
            let mut best_f = 1u16;
            for (i, &f) in freq.iter().enumerate() {
                if f > best_f {
                    best_f = f;
                    best = Some(i);
                }
            }
            let idx = best.expect("PROB_SCALE >= 256 guarantees reducible symbol");
            freq[idx] -= 1;
            diff += 1;
        }

        Self::from_normalized_freq(freq)
    }

    pub fn from_normalized_freq(freq: [u16; 256]) -> Self {
        let mut cum = [0u16; 257];
        let mut lookup = vec![0u8; PROB_SCALE as usize];
        let mut acc = 0u16;
        for s in 0..256 {
            cum[s] = acc;
            let f = freq[s];
            for slot in acc..(acc + f) {
                lookup[slot as usize] = s as u8;
            }
            acc += f;
        }
        cum[256] = acc;
        debug_assert_eq!(acc as u32, PROB_SCALE);
        Self { freq, cum, lookup }
    }

    /// Compactly serialize normalized frequency table (`freq` sums to 4096).
    pub fn write_table(&self, out: &mut Vec<u8>) {
        // Count active symbols
        let mut active_syms = Vec::new();
        for s in 0..256 {
            if self.freq[s] > 0 {
                active_syms.push(s as u8);
            }
        }
        if active_syms.len() == 1 {
            // Mode 0: single constant symbol (2 bytes total!)
            out.push(0);
            out.push(active_syms[0]);
            return;
        }
        if active_syms.len() <= 32 {
            // Mode 1: sparse symbol list
            out.push(1);
            out.push(active_syms.len() as u8);
            for &s in &active_syms {
                out.push(s);
            }
            // Write first N-1 frequencies as varints; last is implied by 4096 - sum!
            for &s in &active_syms[..active_syms.len() - 1] {
                write_varint(out, self.freq[s as usize] as u64);
            }
        } else {
            // Mode 2: 256-bit (32-byte) bitmap + N-1 varints
            out.push(2);
            let mut bitmap = [0u8; 32];
            for &s in &active_syms {
                bitmap[(s as usize) >> 3] |= 1 << (s & 7);
            }
            out.extend_from_slice(&bitmap);
            for &s in &active_syms[..active_syms.len() - 1] {
                write_varint(out, self.freq[s as usize] as u64);
            }
        }
    }

    pub fn read_table(bytes: &[u8], pos: &mut usize) -> Result<Self, QuaAudioError> {
        if *pos >= bytes.len() {
            return Err(QuaAudioError::CorruptedStream(
                "EOF reading rANS table".into(),
            ));
        }
        let mode = bytes[*pos];
        *pos += 1;
        let mut freq = [0u16; 256];
        match mode {
            0 => {
                if *pos >= bytes.len() {
                    return Err(QuaAudioError::CorruptedStream(
                        "EOF reading constant rANS symbol".into(),
                    ));
                }
                let sym = bytes[*pos] as usize;
                *pos += 1;
                freq[sym] = PROB_SCALE as u16;
            }
            1 => {
                if *pos >= bytes.len() {
                    return Err(QuaAudioError::CorruptedStream(
                        "EOF reading sparse rANS count".into(),
                    ));
                }
                let count = bytes[*pos] as usize;
                *pos += 1;
                if count < 2 || count > 256 || *pos + count > bytes.len() {
                    return Err(QuaAudioError::CorruptedStream(
                        "invalid sparse rANS symbol list".into(),
                    ));
                }
                let syms = bytes[*pos..*pos + count].to_vec();
                *pos += count;
                let mut sum = 0u32;
                for &s in &syms[..count - 1] {
                    let f = read_varint(bytes, pos)? as u32;
                    if f == 0 || sum + f >= PROB_SCALE {
                        return Err(QuaAudioError::CorruptedStream(
                            "invalid sparse rANS frequency".into(),
                        ));
                    }
                    freq[s as usize] = f as u16;
                    sum += f;
                }
                freq[syms[count - 1] as usize] = (PROB_SCALE - sum) as u16;
            }
            2 => {
                if *pos + 32 > bytes.len() {
                    return Err(QuaAudioError::CorruptedStream(
                        "EOF reading rANS bitmap".into(),
                    ));
                }
                let mut syms = Vec::with_capacity(128);
                for s in 0..256usize {
                    if (bytes[*pos + (s >> 3)] & (1 << (s & 7))) != 0 {
                        syms.push(s as u8);
                    }
                }
                *pos += 32;
                if syms.len() < 2 {
                    return Err(QuaAudioError::CorruptedStream(
                        "invalid rANS bitmap count".into(),
                    ));
                }
                let mut sum = 0u32;
                for &s in &syms[..syms.len() - 1] {
                    let f = read_varint(bytes, pos)? as u32;
                    if f == 0 || sum + f >= PROB_SCALE {
                        return Err(QuaAudioError::CorruptedStream(
                            "invalid rANS frequency".into(),
                        ));
                    }
                    freq[s as usize] = f as u16;
                    sum += f;
                }
                freq[syms[syms.len() - 1] as usize] = (PROB_SCALE - sum) as u16;
            }
            _ => {
                return Err(QuaAudioError::CorruptedStream(format!(
                    "unknown rANS table mode {mode}"
                )));
            }
        }
        Ok(Self::from_normalized_freq(freq))
    }
}

/// Encode `symbols` with per-position context indices (`contexts[i] < num_contexts`)
/// into a single shared 32-bit rANS stream.
pub fn rans_encode_contextual(symbols: &[u8], contexts: &[u8], num_contexts: usize) -> Vec<u8> {
    debug_assert_eq!(symbols.len(), contexts.len());
    let mut out = Vec::new();
    write_varint(&mut out, symbols.len() as u64);
    if symbols.is_empty() {
        return out;
    }

    let mut counts = vec![[0u32; 256]; num_contexts];
    for (&s, &c) in symbols.iter().zip(contexts.iter()) {
        counts[c as usize][s as usize] += 1;
    }
    let models: Vec<RansModel> = counts.iter().map(RansModel::from_counts).collect();
    for model in &models {
        model.write_table(&mut out);
    }

    // If every context has only 1 active symbol, zero payload bytes are needed!
    if models
        .iter()
        .all(|m| m.freq.iter().any(|&f| f as u32 == PROB_SCALE))
    {
        return out;
    }

    let mut state: u32 = RANS_L;
    let mut rev_bytes: Vec<u8> = Vec::with_capacity(symbols.len());

    for (&sym, &ctx) in symbols.iter().zip(contexts.iter()).rev() {
        let model = &models[ctx as usize];
        let freq = model.freq[sym as usize] as u32;
        let start = model.cum[sym as usize] as u32;
        let x_max = ((RANS_L >> PROB_BITS) << 8) * freq;
        while state >= x_max {
            rev_bytes.push((state & 0xFF) as u8);
            state >>= 8;
        }
        state = ((state / freq) << PROB_BITS) + (state % freq) + start;
    }

    out.extend_from_slice(&state.to_le_bytes());
    rev_bytes.reverse();
    write_varint(&mut out, rev_bytes.len() as u64);
    out.extend_from_slice(&rev_bytes);
    out
}

/// Decode a contextual rANS stream where the caller supplies `ctx_fn(index, decoded_so_far)`.
pub fn rans_decode_contextual<F>(
    bytes: &[u8],
    pos: &mut usize,
    num_contexts: usize,
    mut ctx_fn: F,
) -> Result<Vec<u8>, QuaAudioError>
where
    F: FnMut(usize, &[u8]) -> usize,
{
    let len = read_varint(bytes, pos)? as usize;
    if len == 0 {
        return Ok(Vec::new());
    }
    if len > 256 * 1024 * 1024 {
        return Err(QuaAudioError::CorruptedStream(
            "rANS length exceeds safety limit".into(),
        ));
    }

    let mut models = Vec::with_capacity(num_contexts);
    for _ in 0..num_contexts {
        models.push(RansModel::read_table(bytes, pos)?);
    }

    let mut out = Vec::with_capacity(len);
    if models
        .iter()
        .all(|m| m.freq.iter().any(|&f| f as u32 == PROB_SCALE))
    {
        for i in 0..len {
            let ctx = ctx_fn(i, &out);
            let sym = models[ctx].lookup[0];
            out.push(sym);
        }
        return Ok(out);
    }

    if *pos + 4 > bytes.len() {
        return Err(QuaAudioError::CorruptedStream(
            "EOF reading rANS initial state".into(),
        ));
    }
    let mut state = u32::from_le_bytes(bytes[*pos..*pos + 4].try_into().unwrap());
    *pos += 4;
    let payload_len = read_varint(bytes, pos)? as usize;
    if *pos + payload_len > bytes.len() {
        return Err(QuaAudioError::CorruptedStream(
            "truncated rANS payload".into(),
        ));
    }
    let payload = &bytes[*pos..*pos + payload_len];
    *pos += payload_len;
    let mut p_idx = 0usize;

    for i in 0..len {
        let ctx = ctx_fn(i, &out);
        let model = &models[ctx];
        let slot = (state & (PROB_SCALE - 1)) as usize;
        let sym = model.lookup[slot];
        let freq = model.freq[sym as usize] as u32;
        let start = model.cum[sym as usize] as u32;
        state = freq * (state >> PROB_BITS) + (slot as u32) - start;
        while state < RANS_L {
            if p_idx >= payload.len() {
                return Err(QuaAudioError::CorruptedStream(
                    "rANS renormalization underrun".into(),
                ));
            }
            state = (state << 8) | (payload[p_idx] as u32);
            p_idx += 1;
        }
        out.push(sym);
    }

    Ok(out)
}

/// Order-0 rANS convenience wrapper.
pub fn rans_encode_order0(symbols: &[u8]) -> Vec<u8> {
    let ctx = vec![0u8; symbols.len()];
    rans_encode_contextual(symbols, &ctx, 1)
}

pub fn rans_decode_order0(bytes: &[u8], pos: &mut usize) -> Result<Vec<u8>, QuaAudioError> {
    rans_decode_contextual(bytes, pos, 1, |_, _| 0)
}

/// Order-1 4-bucket magnitude context rANS (`prev_byte >> 6` in `0..4`).
pub fn rans_encode_order1_bucketed(symbols: &[u8]) -> Vec<u8> {
    let mut ctx = Vec::with_capacity(symbols.len());
    let mut prev = 0u8;
    for &s in symbols {
        ctx.push(prev >> 6);
        prev = s;
    }
    rans_encode_contextual(symbols, &ctx, 4)
}

pub fn rans_decode_order1_bucketed(
    bytes: &[u8],
    pos: &mut usize,
) -> Result<Vec<u8>, QuaAudioError> {
    rans_decode_contextual(bytes, pos, 4, |i, decoded| {
        if i == 0 {
            0
        } else {
            (decoded[i - 1] >> 6) as usize
        }
    })
}

/// Logarithmic 8-bucket magnitude context classifier for skewed spectral/quotient streams.
#[inline]
pub fn mag_ctx8(b: u8) -> usize {
    match b {
        0 => 0,
        1 => 1,
        2..=3 => 2,
        4..=7 => 3,
        8..=15 => 4,
        16..=63 => 5,
        64..=191 => 6,
        _ => 7,
    }
}

/// Order-1 8-bucket logarithmic magnitude context rANS.
pub fn rans_encode_order1_mag8(symbols: &[u8]) -> Vec<u8> {
    let mut ctx = Vec::with_capacity(symbols.len());
    let mut prev = 0u8;
    for &s in symbols {
        ctx.push(mag_ctx8(prev) as u8);
        prev = s;
    }
    rans_encode_contextual(symbols, &ctx, 8)
}

pub fn rans_decode_order1_mag8(bytes: &[u8], pos: &mut usize) -> Result<Vec<u8>, QuaAudioError> {
    rans_decode_contextual(bytes, pos, 8, |i, decoded| {
        if i == 0 {
            0
        } else {
            mag_ctx8(decoded[i - 1])
        }
    })
}

/// Choose optimal Rice parameter `k in 0..=20` for unsigned ZigZag spectral magnitudes in a band.
pub fn optimal_rice_k(values: &[u32]) -> u8 {
    if values.is_empty() {
        return 0;
    }
    let sum: u64 = values.iter().map(|&v| v as u64).sum();
    let mean = sum / (values.len() as u64).max(1);
    if mean == 0 {
        return 0;
    }
    // Optimal k ≈ floor(log2(mean * ln(2)))
    let scaled = (mean * 181) >> 8; // 181/256 ≈ 0.707 ≈ ln(2)
    if scaled == 0 {
        0
    } else {
        (63 - scaled.leading_zeros()).min(20) as u8
    }
}

/// Split unsigned spectral integers using Rice parameter `k` into:
/// - `quot_stream`: structured byte symbols (`0..=254` direct quotient, `255` + varint overflow)
/// - `rem_writer`: uniform `k`-bit remainders
pub fn split_rice_band(
    values: &[u32],
    k: u8,
    quot_stream: &mut Vec<u8>,
    rem_writer: &mut BitWriter,
) {
    let shift = k as u32;
    let mask = if shift == 0 { 0 } else { (1u32 << shift) - 1 };
    for &v in values {
        let q = v >> shift;
        if q < 255 {
            quot_stream.push(q as u8);
        } else {
            quot_stream.push(255);
            write_varint(quot_stream, (q - 255) as u64);
        }
        if shift > 0 {
            rem_writer.write_bits(v & mask, shift);
        }
    }
}

/// Inverse of `split_rice_band`.
pub fn unsplit_rice_band(
    count: usize,
    k: u8,
    quot_stream: &[u8],
    quot_pos: &mut usize,
    rem_reader: &mut BitReader<'_>,
    out: &mut [u32],
) -> Result<(), QuaAudioError> {
    let shift = k as u32;
    for slot in out.iter_mut().take(count) {
        if *quot_pos >= quot_stream.len() {
            return Err(QuaAudioError::CorruptedStream(
                "EOF in Rice quotient stream".into(),
            ));
        }
        let b = quot_stream[*quot_pos];
        *quot_pos += 1;
        let q = if b < 255 {
            b as u32
        } else {
            255u32.saturating_add(read_varint(quot_stream, quot_pos)? as u32)
        };
        let rem = if shift > 0 {
            rem_reader.read_bits(shift)?
        } else {
            0
        };
        *slot = (q << shift) | rem;
    }
    Ok(())
}

/// Pack ZigZag integers in `0..=2` as Base-3 quintets (5 symbols -> 1 byte in `0..=242`).
pub fn pack_base3_quintets(values: &[u32], out: &mut Vec<u8>) {
    for chunk in values.chunks(5) {
        let mut acc = 0u8;
        let mut mul = 1u8;
        for &v in chunk {
            acc += (v as u8) * mul;
            mul *= 3;
        }
        out.push(acc);
    }
}

/// Inverse of `pack_base3_quintets`.
pub fn unpack_base3_quintets(
    count: usize,
    src: &[u8],
    pos: &mut usize,
    out: &mut [u32],
) -> Result<(), QuaAudioError> {
    let n_bytes = (count + 4) / 5;
    if *pos + n_bytes > src.len() {
        return Err(QuaAudioError::CorruptedStream(
            "EOF in base-3 quintet stream".into(),
        ));
    }
    let mut out_i = 0usize;
    for bi in 0..n_bytes {
        let mut val = src[*pos + bi];
        for _ in 0..5 {
            if out_i < count {
                out[out_i] = (val % 3) as u32;
                val /= 3;
                out_i += 1;
            }
        }
    }
    *pos += n_bytes;
    Ok(())
}

/// Pack ZigZag integers in `0..=4` as Base-5 triplets (3 symbols -> 1 byte in `0..=124`).
pub fn pack_base5_triplets(values: &[u32], out: &mut Vec<u8>) {
    for chunk in values.chunks(3) {
        let mut acc = 0u8;
        let mut mul = 1u8;
        for &v in chunk {
            acc += (v as u8) * mul;
            mul *= 5;
        }
        out.push(acc);
    }
}

/// Inverse of `pack_base5_triplets`.
pub fn unpack_base5_triplets(
    count: usize,
    src: &[u8],
    pos: &mut usize,
    out: &mut [u32],
) -> Result<(), QuaAudioError> {
    let n_bytes = (count + 2) / 3;
    if *pos + n_bytes > src.len() {
        return Err(QuaAudioError::CorruptedStream(
            "EOF in base-5 triplet stream".into(),
        ));
    }
    let mut out_i = 0usize;
    for bi in 0..n_bytes {
        let mut val = src[*pos + bi];
        for _ in 0..3 {
            if out_i < count {
                out[out_i] = (val % 5) as u32;
                val /= 5;
                out_i += 1;
            }
        }
    }
    *pos += n_bytes;
    Ok(())
}

/// Emit ZigZag residual values into `(ctrl, quot, micro, rem_writer)` using
/// `255` (all-zero), `253` (Base-3 quintet), `254` (Base-5 triplet), or `k in 0..=20` (Rice).
pub fn emit_residual_band_subhdr(
    values: &[u32],
    ctrl: &mut Vec<u8>,
    quot: &mut Vec<u8>,
    micro: &mut Vec<u8>,
    rem_writer: &mut BitWriter,
) {
    let max_zz = values.iter().copied().max().unwrap_or(0);
    if max_zz == 0 {
        ctrl.push(255);
    } else if max_zz <= 2 {
        ctrl.push(253);
        pack_base3_quintets(values, micro);
    } else if max_zz <= 4 {
        ctrl.push(254);
        pack_base5_triplets(values, micro);
    } else {
        let k = optimal_rice_k(values);
        ctrl.push(k);
        split_rice_band(values, k, quot, rem_writer);
    }
}

/// Inverse of `emit_residual_band_subhdr`.
#[allow(clippy::too_many_arguments)]
pub fn read_residual_band_subhdr(
    count: usize,
    ctrl: &[u8],
    cpos: &mut usize,
    quot: &[u8],
    qpos: &mut usize,
    micro: &[u8],
    upos: &mut usize,
    rem_reader: &mut BitReader<'_>,
    out: &mut [u32],
) -> Result<(), QuaAudioError> {
    if *cpos >= ctrl.len() {
        return Err(QuaAudioError::CorruptedStream(
            "EOF reading residual band sub-header".into(),
        ));
    }
    let tag = ctrl[*cpos];
    *cpos += 1;
    match tag {
        255 => {
            out[..count].fill(0);
            Ok(())
        }
        253 => unpack_base3_quintets(count, micro, upos, out),
        254 => unpack_base5_triplets(count, micro, upos, out),
        k if k <= 24 => unsplit_rice_band(count, k, quot, qpos, rem_reader, out),
        _ => Err(QuaAudioError::CorruptedStream(format!(
            "invalid residual band sub-header {tag}"
        ))),
    }
}
