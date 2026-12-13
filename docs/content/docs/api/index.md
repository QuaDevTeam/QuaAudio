---
title: "API 参考"
navTitle: "API 参考"
description: "QuaAudio 完整 API 参考手册：覆盖 npm @quajs/quaaudio 各子路径导出与原生 Rust quaaudio crate 全部公开符号。"
image: "/brand/quaaudio.png"
order: 8
---

按语言查阅完整签名与类型定义：[TypeScript / WASM API 参考](/docs/api/typescript)、[Rust API 参考](/docs/api/rust)。

## 入口总览

### TypeScript（`@quajs/quaaudio`）

| 入口路径 | 适用环境 | 核心导出 |
| --- | --- | --- |
| `@quajs/quaaudio` | 浏览器 / Node / Worker | `encodeWavToQuaAudio`、`encodePcmToQuaAudio`、`decodeQuaAudio`、`decodeSolidBankTrack`、`unmountSolidBank`、`buildSolidBankFromWavs`、`encodeDecodedToWav` |
| `@quajs/quaaudio/decoder` | 浏览器 / Node / Worker | `decodeQuaAudio`, `decodeSolidBankTrack`, `unmountSolidBank`, `encodeDecodedToWav` |
| `@quajs/quaaudio/web-audio` | 浏览器 WebAudio | `createAudioBufferFromDecoded`、`decodeQuaAudioToAudioBuffer`、`isQuaAudioPayload` |
| `@quajs/quaaudio/assets` | 通用 JS / 旧宿主 | `resolveQuaAudioToWavBytes` |
| `@quajs/quaaudio/quack` | Node.js 构建管线 | `packAudioAssetsIntoSolidBank`、`QuaAudioPlugin`、`transcodeAudioBufferToQaa`、`decodeSourceAudioToWavBytes`、`formatSolidBankShardName` |
| `@quajs/quaaudio/header` | 纯 JS / QuickJS | `inspectQuaAudio`、`parseQuaAudioPointer`、`createQuaAudioPointer`、`isQuaAudio`、`isQuaAudioBank`、`isQuaAudioPointer`、`isQuaAudioPayload` |

### Rust（`quaaudio` crate）

| 模块 | 核心导出 |
| --- | --- |
| `quaaudio`（根模块） | `decode_qaa`、`pcm_i32_to_f32` 以及从各子模块重导出的常用类型与函数 |
| `quaaudio::format` | `QaaHeader`、`ClusterEntry`、`QaarPointer`、`CodecMode`、`SamplePrecision`、`QuaAudioError`、`is_qaa`/`is_qaab`/`is_qaar` |
| `quaaudio::lossless` | `encode_lossless_qaa`、`decode_lossless_qaa` |
| `quaaudio::lossy` | `encode_lossy_vbr_qaa`、`decode_lossy_vbr_qaa` |
| `quaaudio::stream` | `QaaStreamDecoder`（`new`、`header`、`sample_cursor`、`seek_to_sample`、`read_interleaved_f32`） |
| `quaaudio::bank` | `build_solid_bank`、`decode_bank_track`、`list_solid_bank`、`create_qaar_stub`、`SolidBankArchive`、`BankTrackInput`、`BankTrackMeta`、`DecodedAudio` |
| `quaaudio::wav` | `parse_wav`、`write_wav_exact`、`write_wav_pcm16`、`WavData` |
