---
title: "Container specifications"
description: "Exact byte layouts, header bitfields, cluster seek tables, and registered MIME types for QAA1, QAAB, and QAAR."
image: "/brand/quaaudio.png"
order: 7
---

All three containers use little-endian encoding and LEB128 varints, and their headers and magic bytes can be parsed without WebAssembly.

## Magic headers & MIME types

| Container | Extension | 4-byte magic | MIME type | Role |
| --- | --- | --- | --- | --- |
| Single-track stream | `.qaa` | `QAA1` (`51 41 41 31`) | `audio/x-quaaudio` | Standalone track with embedded cluster seek table |
| Multi-track solid bank | `.qaab` | `QAAB` (`51 41 41 42`) | `application/x-quaaudio-bank` | Cross-track 3-stream solid chunks with trailing CRC-32 |
| Bank reference stub | — | `QAAR` (`51 41 41 52`) | `audio/x-quaaudio-ref` | Compact logical-path pointer targeting `(bankPath, trackKey)` |

## `.qaa` track format (`QAA1`)

### Fixed 48-byte header (`QaaHeader`)

| Byte range | Size | Type | Field | Description |
| --- | --- | --- | --- | --- |
| `0..4` | 4 B | `[u8; 4]` | `magic` | ASCII `"QAA1"` |
| `4` | 1 B | `u8` | `version` | Container version: `2` for lossless files and `Int32` precision, `1` otherwise. Decoders accept `1` and `2` |
| `5` | 1 B | `u8` | `flags` | `bit 0`: `1` = `LossyVbr`, `0` = `Lossless`; `bit 1`: `solid_clusters`; `bits 2..4`: precision (`0=Int8, 1=Int16, 2=Int24, 3=Float32, 4=Int32`) |
| `6` | 1 B | `u8` | `channels` | Channel count (`1..=8`) |
| `7` | 1 B | `u8` | `reserved` | Zero byte |
| `8..12` | 4 B | `u32 LE` | `sample_rate` | Sample rate in Hz (`1..=768000`) |
| `12..20` | 8 B | `u64 LE` | `total_samples` | Total frames per channel (including elided silence) |
| `20..28` | 8 B | `u64 LE` | `leading_silent_samples` | Exact leading zero-sample frames omitted |
| `28..36` | 8 B | `u64 LE` | `trailing_silent_samples` | Exact trailing zero-sample frames omitted |
| `36..40` | 4 B | `u32 LE` | `mode_param` | `0` for lossless; `target_ratio * 100` for lossy VBR (e.g., `1200` = `12.00x`) |
| `40..42` | 2 B | `u16 LE` | `cluster_frames` | MDCT frames per cluster (default `64` = `65,536` samples) |
| `42..44` | 2 B | `u16 LE` | `reserved2` | Zero-padded |
| `44..48` | 4 B | `u32 LE` | `audio_crc32` | IEEE 802.3 CRC-32 over raw `i32` interleaved PCM samples (IEEE-754 bit patterns for version 2 `Float32`) |

### Cluster seek table & payloads

Immediately following the 48-byte header:

1. `num_clusters` (`u32 LE`, 4 bytes)
2. `num_clusters` × 20-byte `ClusterEntry` records:
   - `sample_offset` (`u64 LE`)
   - `sample_count` (`u32 LE`)
   - `compressed_size` (`u32 LE`)
   - `flags` (`u32 LE`: all-zero cluster `0x01`, version 1 M/S stereo `0x02`, time-domain cluster `0x04`)
3. Contiguous cluster payload blocks.

Version 1 lossless `Float32` files stored float input as 24-bit integers; decoders convert them to IEEE-754 bit patterns after the CRC check, so every lossless `Float32` buffer has the same meaning.

### Time-domain lossless cluster payload (`0x04`)

| Field | Encoding | Contents |
| --- | --- | --- |
| `flags` | `u8` | `bits 0..1`: stereo mode (`0=L/R, 1=M/S, 2=L/S, 3=R/S`); `bit 2`: float layer present |
| `pre_shift` | `u8` | Wasted bits shared by all channels |
| Float layer | `u8` max exponent, `u8` flags, varint length, bytes | Only for `Float32`: escaped specials and raw low mantissa bits |
| Side info | varint length + bitstream | Channel kinds (zero, constant, LPC), per-channel shift and initial context, context map, rANS code lengths, and LPC blocks (size, order, precision shift, Rice-coded coefficients, 32-bit flag) |
| rANS words | varint length + `u16 LE` words | Residual tokens from two interleaved rANS states per channel |
| Raw bits | rest of the payload | Low-order residual bits, read forward |

## `.qaab` solid audio bank (`QAAB`)

| Region | Encoding | Contents |
| --- | --- | --- |
| Header (8 B) | Fixed | `QAAB` (4 B) + `version` (1 B: `2` when the bank holds lossless or `Int32` tracks, otherwise `1`) + `flags` (1 B, `bit 0 = 1` when shared 256-entry LBG codebook is present) + `reserved` (2 B) |
| LBG codebook (optional) | Varint length + `solid_compress` | Flattened `256 × 32` byte spectral envelope codebook |
| Directory (`dir`) | Varint length + `solid_compress` | Chunk stream sizes `[s0, s1, s2, raw_rem]`, TSP-ordered track metadata, and per-cluster byte spans |
| Solid chunks | Concatenated stream blocks | For each chunk: `comp_s0` (`meta`/`ctrl`), `comp_s1` (`quot`), `comp_s2` (`micro`), and `raw_remainders` |
| Trailer (4 B) | `u32 LE` | IEEE 802.3 CRC-32 computed over every preceding byte |

## `QAAR` pointer record (`24 + bank_len + key_len` bytes)

| Byte range | Size | Type | Field | Description |
| --- | --- | --- | --- | --- |
| `0..4` | 4 B | `[u8; 4]` | `magic` | ASCII `"QAAR"` |
| `4` | 1 B | `u8` | `version` | Version (`2` for `Int32` precision, otherwise `1`) |
| `5` | 1 B | `u8` | `channels` | Channel count |
| `6` | 1 B | `u8` | `precision` | Precision code (`0..4`, as in the `.qaa` header) |
| `7` | 1 B | `u8` | `reserved` | Zero byte |
| `8..12` | 4 B | `u32 LE` | `sample_rate` | Sample rate in Hz |
| `12..20` | 8 B | `u64 LE` | `total_samples` | Total frames per channel |
| `20..22` | 2 B | `u16 LE` | `bank_len` | UTF-8 byte length of `bank_path` |
| `22..24` | 2 B | `u16 LE` | `key_len` | UTF-8 byte length of `track_key` |
| `24..` | `bank_len` + `key_len` | UTF-8 | `bank_path`, `track_key` | e.g., `data/__quaaudio__/solid.qaab` and `default:audio/voice/001.ogg` |
