---
title: "Rust & cluster streaming"
description: "Integrate the pure-Rust quaaudio crate natively: full-track coding, O(1)-memory QaaStreamDecoder streaming, and SolidBankArchive LRU playback."
image: "/brand/quaaudio.png"
order: 2
---

The `quaaudio` crate (located in `native/` with no third-party crate dependencies) implements both the native binaries and the embedded WASM engine. Native Rust callers also have access to `QaaStreamDecoder` for bounded-memory streaming and `SolidBankArchive` for repeated bank playback. Full struct and function signatures are listed in the [Rust API Reference](/docs/en/api/rust).

## Adding the crate

Depend on `native/` locally or via Git in your `Cargo.toml`:

```toml
[dependencies]
# Local checkout path
quaaudio = { path = "../QuaAudio/native" }

# Or Git dependency
# quaaudio = { git = "https://github.com/QuaDevTeam/QuaAudio.git" }
```

## Encoding and full-track decoding

Use `encode_lossless_qaa`, `encode_lossy_vbr_qaa`, and `decode_qaa`:

```rust
use quaaudio::{
    decode_qaa, encode_lossless_qaa, encode_lossy_vbr_qaa, QuaAudioError, SamplePrecision,
};

pub fn roundtrip_demo(pcm_i32: &[i32], pcm_f32: &[f32]) -> Result<(), QuaAudioError> {
    // Lossless with solid clusters enabled
    let lossless = encode_lossless_qaa(pcm_i32, 2, 48_000, SamplePrecision::Int16, true)?;
    let dec = decode_qaa(&lossless)?;
    assert_eq!(dec.pcm_i32.as_deref(), Some(pcm_i32));

    // Perceptual spatial VBR targeting 12.0x compression
    let lossy = encode_lossy_vbr_qaa(pcm_f32, 2, 48_000, SamplePrecision::Int16, 12.0, true)?;
    let lossy_dec = decode_qaa(&lossy)?;
    assert_eq!(lossy_dec.pcm_f32.len(), pcm_f32.len());
    Ok(())
}
```

## `QaaStreamDecoder`: bounded-memory streaming

Decoding an entire multi-minute BGM track into RAM allocates tens of megabytes of PCM. `QaaStreamDecoder` reads only the 48-byte `QaaHeader` and the 20-byte-per-cluster `ClusterEntry` table upfront, then decodes only the active 64-frame cluster (65,536 samples ≈ 1.36s at 48 kHz) as playback advances or seeks:

```rust
use std::sync::Arc;
use quaaudio::{QaaStreamDecoder, QuaAudioError};

pub fn stream_bgm(qaa_bytes: Arc<[u8]>) -> Result<Vec<f32>, QuaAudioError> {
    let mut decoder = QaaStreamDecoder::new(qaa_bytes)?;
    let channels = decoder.header().channels as usize;

    // Sample-accurate O(log C) seeking with TDAC overlap continuity
    decoder.seek_to_sample(48_000 * 10)?;

    let mut ring_buf = vec![0.0f32; 512 * channels];
    let mut collected = Vec::new();
    loop {
        let written = decoder.read_interleaved_f32(&mut ring_buf)?;
        if written == 0 {
            break;
        }
        collected.extend_from_slice(&ring_buf[..written]);
    }
    Ok(collected)
}
```

Seeking or reading inside `leading_silent_samples` or trailing silence writes zeros directly without allocating or decompressing clusters. In `LossyVbr` mode, `QaaStreamDecoder` maintains `lossy_tail` overlap buffers across clusters and restores overlap state accurately across mid-track seeks to match `decode_qaa`.

## Building and serving `.qaab` solid banks

When playing many dialogue lines or sound effects from a bank, use `SolidBankArchive::open` rather than stateless `decode_bank_track`. `SolidBankArchive` validates the bank CRC-32 and decompresses the directory once, indexes tracks in a `HashMap`, and maintains a mutex-guarded 2-slot LRU cache of decompressed solid chunks:

```rust
use std::sync::Arc;
use quaaudio::{
    build_solid_bank, BankTrackInput, CodecMode, QuaAudioError,
    SamplePrecision, SolidBankArchive, DEFAULT_SOLID_CHUNK_BUDGET,
};

pub fn build_and_serve(clips: Vec<(String, Vec<i32>)>) -> Result<(), QuaAudioError> {
    let inputs: Vec<BankTrackInput> = clips
        .into_iter()
        .map(|(key, pcm_i32)| {
            let pcm_f32 = quaaudio::pcm_i32_to_f32(&pcm_i32, SamplePrecision::Int16);
            BankTrackInput {
                key,
                sample_rate: 48_000,
                channels: 1,
                precision: SamplePrecision::Int16,
                mode: CodecMode::Lossless,
                pcm_i32,
                pcm_f32,
            }
        })
        .collect();

    let (bank_bytes, _metas) = build_solid_bank(&inputs, DEFAULT_SOLID_CHUNK_BUDGET)?;

    let archive = SolidBankArchive::open(Arc::from(bank_bytes))?;
    let line = archive.decode_track("voice/ch01/001.ogg")?;
    println!("decoded {} samples at {} Hz", line.total_samples, line.sample_rate);
    Ok(())
}
```

## Native RIFF/WAVE helpers

`quaaudio::wav` provides zero-dependency WAV parsing and serialization for `Int8`, `Int16`, `Int24`, `Int32`, and `Float32`, including `WAVE_FORMAT_EXTENSIBLE` (`0xFFFE`):

- `parse_wav(&bytes)` populates both exact `pcm_i32` (IEEE-754 bit patterns for `Float32`) and normalized `pcm_f32`.
- `write_wav_exact(...)` writes the exact samples back in their original format, or IEEE Float32 (`fmt_tag = 3`).
- `encode_wav_lossless(&bytes, level)` and `decode_qaa_to_wav(&bytes)` round-trip a WAV file bit-exactly.
- `write_wav_pcm16(...)` emits standard 16-bit PCM WAV for legacy audio sinks.
