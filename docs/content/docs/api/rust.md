---
title: "Rust API 参考"
navTitle: "Rust API"
description: "quaaudio Rust crate 全部公开模块、核心编解码函数、QaaStreamDecoder 流式解码器与 SolidBankArchive API 签名。"
image: "/brand/quaaudio.png"
order: 2
---

`quaaudio` crate 版本为 `0.1.0`（`edition = "2021"`，无第三方依赖），核心符号均重导出至 crate 根模块。

## 根模块入口（`quaaudio`）

```rust
pub fn pcm_i32_to_f32(pcm: &[i32], precision: SamplePrecision) -> Vec<f32>
pub fn decode_qaa(bytes: &[u8]) -> Result<DecodedAudio, QuaAudioError>
```

`decode_qaa` 自动分派 `CodecMode::Lossless`（填充 `pcm_i32: Some(...)` 与 `pcm_f32`）和 `CodecMode::LossyVbr`（`pcm_i32: None` 与 `pcm_f32`）。

## 编解码模块（`lossless` 与 `lossy`）

`encode_lossless_qaa_with_level`、`encode_lossy_vbr_qaa_with_level` 和 `build_solid_bank_with_level` 在对应原函数的参数列表末尾增加 `CompressionLevel`。原函数默认使用 `CompressionLevel::Standard`。传入 `CompressionLevel::High` 可启用额外的无损预测搜索，并优先缩小 VBR 文件。解码接口保持不变。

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

## 分簇流式解码器（`stream::QaaStreamDecoder`）

```rust
impl QaaStreamDecoder {
    pub fn new(bytes: Arc<[u8]>) -> Result<Self, QuaAudioError>;
    pub fn header(&self) -> &QaaHeader;
    pub fn sample_cursor(&self) -> u64;
    pub fn seek_to_sample(&mut self, sample_idx: u64) -> Result<(), QuaAudioError>;
    pub fn read_interleaved_f32(&mut self, dst: &mut [f32]) -> Result<usize, QuaAudioError>;
}
```

`read_interleaved_f32` 将按声道对齐的采样写入 `dst`，返回写入的 `f32` 元素总个数（`frames * channels`），到达文件尾返回 `0`。

## 固实音频包（`bank`）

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

## 容器与基础类型（`format`）

- 常量：`QAA_MAGIC`、`QAAB_MAGIC`、`QAAR_MAGIC`、`FORMAT_VERSION = 1`、`FRAME_SAMPLES = 1024`、`SHORT_SAMPLES = 128`、`SHORT_BLOCKS_PER_FRAME = 8`、`DEFAULT_CLUSTER_FRAMES = 64`。
- 模式与精度：
  - `CodecMode::Lossless`（默认）| `CodecMode::LossyVbr { target_ratio_x100: u32 }`
  - `SamplePrecision::{Int8, Int16, Int24, Float32}`
- 结构体：`QaaHeader`、`ClusterEntry`、`QaarPointer`、`QuaAudioError`。
- 识别辅助：`is_qaa`、`is_qaab`、`is_qaar`。

## WAV 工具（`wav`）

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
