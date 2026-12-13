---
title: "Rust API Reference"
navTitle: "Rust API"
description: "Complete Rust crate API reference for quaaudio: lossless/lossy coding, QaaStreamDecoder, SolidBankArchive, container types, and WAV helpers."
image: "/brand/quaaudio.png"
order: 2
---

`quaaudio` crate version `0.1.0` (`edition = "2021"`, zero third-party dependencies) re-exports all primary symbols at the crate root.

## Crate root (`quaaudio`)

```rust
pub fn pcm_i32_to_f32(pcm: &[i32], precision: SamplePrecision) -> Vec<f32>
pub fn decode_qaa(bytes: &[u8]) -> Result<DecodedAudio, QuaAudioError>
```

`decode_qaa` dispatches `CodecMode::Lossless` (populating both `pcm_i32: Some(...)` and `pcm_f32`) or `CodecMode::LossyVbr` (`pcm_i32: None`).

## Encoding & decoding (`lossless` & `lossy`)

`encode_lossless_qaa_with_level`, `encode_lossy_vbr_qaa_with_level` and `build_solid_bank_with_level` take the same arguments as their original functions plus a final `CompressionLevel`. The original functions select `CompressionLevel::Standard`. Pass `CompressionLevel::High` for an extra lossless prediction pass and size-first VBR packing. The decoder API stays the same.

```rust
pub fn encode_lossless_qaa(
    interleaved_pcm: &[i32],
    channels: u8,
    sample_rate: u32,
    precision: SamplePrecision,
    solid_clusters: bool,
) -> Result<Vec<u8>, QuaAudioError>

pub fn decode_lossless_qaa(
    bytes: &[u8],
    header: &QaaHeader,
) -> Result<Vec<i32>, QuaAudioError>

pub fn encode_lossy_vbr_qaa(
    interleaved_f32: &[f32],
    channels: u8,
    sample_rate: u32,
    precision: SamplePrecision,
    target_ratio: f32,
    solid_clusters: bool,
) -> Result<Vec<u8>, QuaAudioError>

pub fn decode_lossy_vbr_qaa(
    bytes: &[u8],
    header: &QaaHeader,
) -> Result<Vec<f32>, QuaAudioError>
```

## Streaming decoder (`stream::QaaStreamDecoder`)

```rust
impl QaaStreamDecoder {
    pub fn new(bytes: Arc<[u8]>) -> Result<Self, QuaAudioError>;
    pub fn header(&self) -> &QaaHeader;
    pub fn sample_cursor(&self) -> u64;
    pub fn seek_to_sample(&mut self, sample_idx: u64) -> Result<(), QuaAudioError>;
    pub fn read_interleaved_f32(&mut self, dst: &mut [f32]) -> Result<usize, QuaAudioError>;
}
```

`read_interleaved_f32` writes channel-aligned interleaved floats into `dst` and returns the number of `f32` values written (`0` at EOF).

## Solid audio banks (`bank`)

```rust
pub const DEFAULT_SOLID_CHUNK_BUDGET: usize = 512 * 1024;

pub fn build_solid_bank(
    tracks: &[BankTrackInput],
    solid_chunk_budget: usize,
) -> Result<(Vec<u8>, Vec<BankTrackMeta>), QuaAudioError>;

pub fn list_solid_bank(bytes: &[u8]) -> Result<Vec<BankTrackMeta>, QuaAudioError>;
pub fn decode_bank_track(bytes: &[u8], track_key: &str) -> Result<DecodedAudio, QuaAudioError>;
pub fn create_qaar_stub(bank_path: &str, meta: &BankTrackMeta) -> Vec<u8>;

impl SolidBankArchive {
    pub fn open(bytes: Arc<[u8]>) -> Result<Self, QuaAudioError>;
    pub fn tracks(&self) -> impl Iterator<Item = &BankTrackMeta>;
    pub fn byte_len(&self) -> usize;
    pub fn decode_track(&self, track_key: &str) -> Result<DecodedAudio, QuaAudioError>;
}
```

## Container formats & errors (`format`)

- Constants: `QAA_MAGIC`, `QAAB_MAGIC`, `QAAR_MAGIC`, `FORMAT_VERSION = 1`, `FRAME_SAMPLES = 1024`, `SHORT_SAMPLES = 128`, `SHORT_BLOCKS_PER_FRAME = 8`, `DEFAULT_CLUSTER_FRAMES = 64`.
- Enums:
  - `CodecMode::Lossless` (default) | `CodecMode::LossyVbr { target_ratio_x100: u32 }`
  - `SamplePrecision::{Int8, Int16, Int24, Float32}`
- Structs: `QaaHeader`, `ClusterEntry`, `QaarPointer`, `QuaAudioError`.
- Predicates: `is_qaa`, `is_qaab`, `is_qaar`.

## WAV helpers (`wav`)

```rust
pub struct WavData {
    pub sample_rate: u32,
    pub channels: u8,
    pub precision: SamplePrecision,
    pub pcm_i32: Vec<i32>,
    pub pcm_f32: Vec<f32>,
}

pub fn parse_wav(bytes: &[u8]) -> Result<WavData, QuaAudioError>;
pub fn write_wav_exact(
    sample_rate: u32,
    channels: u8,
    precision: SamplePrecision,
    pcm_i32: Option<&[i32]>,
    pcm_f32: &[f32],
) -> Vec<u8>;
pub fn write_wav_pcm16(
    sample_rate: u32,
    channels: u8,
    pcm_i32: Option<&[i32]>,
    pcm_f32: &[f32],
    precision: SamplePrecision,
) -> Vec<u8>;
```
