---
title: "Rust 与流式解码"
description: "在原生 Rust 应用中集成 quaaudio crate：整轨编解码、O(1) 内存分簇流式解码 QaaStreamDecoder 与固实包读取。"
image: "/brand/quaaudio.png"
order: 2
---

`quaaudio` crate 位于仓库 `native/` 目录，不依赖外部第三方 crate。除整轨编解码外，原生 Rust 还提供面向长音轨实时播放的 `QaaStreamDecoder` 与带区块缓存的 `SolidBankArchive`。完整结构体、枚举和函数签名见 [Rust API 参考](/docs/api/rust)。

## 添加依赖

在项目的 `Cargo.toml` 中通过本地路径或 Git 引用 `native/`：

```toml
[dependencies]
# 本地路径引用
quaaudio = { path = "../QuaAudio/native" }

# 或通过 Git 仓库引用
# quaaudio = { git = "https://github.com/QuaDevTeam/QuaAudio.git" }
```

## 编码与整轨解码

使用 `encode_lossless_qaa`、`encode_lossy_vbr_qaa` 与统一解码入口 `decode_qaa`：

```rust
use quaaudio::{
    decode_qaa, encode_lossless_qaa, encode_lossy_vbr_qaa, QuaAudioError, SamplePrecision,
};

pub fn roundtrip_demo(pcm_i32: &[i32], pcm_f32: &[f32]) -> Result<(), QuaAudioError> {
    // 无损编码（启用帧簇固实压缩 solid_clusters = true）
    let lossless = encode_lossless_qaa(pcm_i32, 2, 48_000, SamplePrecision::Int16, true)?;
    let dec = decode_qaa(&lossless)?;
    assert_eq!(dec.pcm_i32.as_deref(), Some(pcm_i32));

    // 听感空间 VBR（12.0x 目标压缩比）
    let lossy = encode_lossy_vbr_qaa(pcm_f32, 2, 48_000, SamplePrecision::Int16, 12.0, true)?;
    let lossy_dec = decode_qaa(&lossy)?;
    assert_eq!(lossy_dec.pcm_f32.len(), pcm_f32.len());
    Ok(())
}
```

## `QaaStreamDecoder`：内存受限的分簇流式解码

一次性解码整段长篇背景音乐会带来数十 MiB 的 PCM 内存占用。`QaaStreamDecoder` 打开 `.qaa` 载荷时只解析 48 字节 `QaaHeader` 与每簇 20 字节的定位索引表（`ClusterEntry`，默认每簇 64 帧 = 65,536 采样，48 kHz 下约 1.36 秒），回放时按需仅解码当前活跃簇：

```rust
use std::sync::Arc;
use quaaudio::{QaaStreamDecoder, QuaAudioError};

pub fn stream_bgm(qaa_bytes: Arc<[u8]>) -> Result<Vec<f32>, QuaAudioError> {
    let mut decoder = QaaStreamDecoder::new(qaa_bytes)?;
    let channels = decoder.header().channels as usize;

    // O(log C) 采样级定位，VBR 模式同步恢复跨簇 TDAC 重叠状态
    decoder.seek_to_sample(48_000 * 10)?;

    // 按音频回调缓冲大小逐块拉取交错 f32 PCM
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

解码器在实现上处理两类边界情况：位于 `leading_silent_samples` 与尾部静音区间的读取和 `seek_to_sample` 直接填充 `0.0`，不分配簇缓冲也不触发解压；在 `LossyVbr` 模式下，内部维护 `lossy_tail` 重叠窗口缓冲，即便从非簇边界跳转也能恢复 Princen-Bradley 时域混叠抵消波形，输出与全量 `decode_qaa` 对齐。

## 读取与构建 `.qaab` 固实音频包

运行期频繁点播同一固实包内的台词或音效时，应使用 `SolidBankArchive::open` 替代单次函数 `decode_bank_track`。`SolidBankArchive` 只执行一次全包 CRC-32 校验与目录解压，建立基于 `HashMap` 的 `O(1)` 音轨键索引，并内置一个最多缓存 2 个已解压固实区块的线程安全 LRU 缓存：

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

    // 运行时打开固实包并点播台词
    let archive = SolidBankArchive::open(Arc::from(bank_bytes))?;
    let line = archive.decode_track("voice/ch01/001.ogg")?;
    println!("decoded {} samples at {} Hz", line.total_samples, line.sample_rate);
    Ok(())
}
```

## 原生 WAV 读写工具

`quaaudio::wav` 模块内置零依赖的 RIFF/WAVE 解析与写出实现，支持 `Int8`、`Int16`、`Int24`、`Int32` 及 `Float32` 格式（含 `WAVE_FORMAT_EXTENSIBLE 0xFFFE`）：

- `parse_wav(&bytes) -> Result<WavData, QuaAudioError>`：同时生成精确的 `pcm_i32`（`Float32` 为 IEEE-754 位模式）与归一化 `pcm_f32`。
- `write_wav_exact(sample_rate, channels, precision, pcm_i32, pcm_f32) -> Vec<u8>`：按原始格式逐比特写回 RIFF/WAVE（含 IEEE Float32 标签 `3`）。
- `encode_wav_lossless(&bytes, level)` 与 `decode_qaa_to_wav(&bytes)`：WAV 文件逐比特往返。
- `write_wav_pcm16(...) -> Vec<u8>`：输出标准 16-bit PCM WAV，方便对接只支持 16-bit WAV 的外部音频后端。
