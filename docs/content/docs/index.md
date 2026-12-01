---
title: "QuaAudio 开发手册"
description: "了解 QuaAudio 的 Cleanroom 架构、双层固实化设计，以及如何在 TypeScript、Rust 与 Quack 中集成音频编解码能力。"
image: "/brand/quaaudio.png"
order: 0
---

**QuaAudio**（`@quajs/quaaudio` / `quaaudio`）是一套面向 **QuaEngine** 从零编写的 Cleanroom、无专利负担音频编解码器与双层固实（Solid）音频包系统。核心内核完全使用纯 Rust 实现，通过同一份确定性定点与浮点管线编译为原生 Rust 库、独立 CLI 工具以及内嵌于 npm 包中的零外部依赖 WebAssembly 模块。

## 架构与数据流

```text
原始 PCM / WAV / FFmpeg 源音频（.ogg / .mp3 / .flac / .m4a）
   │
   ├──▶ 模式 1：频谱无损（默认，mode: 'lossless'）
   │       └─ Q24 定点 IntMDCT + 6 级静音/冗余省略 ──▶ 100% 逐比特无损还原
   │
   └──▶ 模式 2：听感空间 VBR（mode: 'lossy', targetRatio）
           └─ 全频带 MDCT + Bark/Terhardt 掩蔽 + QAA-Spatial ──▶ 精准控率高保真
   │
   ├──▶ 单轨可定位固实文件（.qaa / QAA1）
   │       └─ 按 64 帧簇（~1.36s @ 48 kHz）拆分为 meta / quot / micro 三流固实压缩
   │
   └──▶ 跨音轨固实音频包（.qaab / QAAB + QAAR 引用桩）
           └─ 32 频带声学指纹 TSP 重排 + LBG 包络码本 + 1 MiB 固实窗口
```

## 模式与容器选型

| 场景 | 推荐形态 | 核心特性 | 适用时机 |
| --- | --- | --- | --- |
| 角色台词、UI 音效、短循环 | **固实 `.qaab` + `QAAR` 指针** | 声学指纹 TSP 聚类、共享 LBG 包络码本、1 MiB 跨文件固实词典 | 资产打包默认方案（`< 15s` 短音频自动进入 `.qaab` 分片） |
| 长篇背景音乐（BGM） | **独立 `.qaa`（无损或 VBR）** | `O(1)` 内存 `QaaStreamDecoder` 按簇流式解码、`O(log C)` 采样级定位 | `>= 15s` 长音轨，避免大块整包加载峰值内存 |
| 归档与母带交付 | **`.qaa` 频谱无损（默认）** | 三步整数剪切 `IntMDCT` + 预加重 / `LPC-8` 竞选、`maxAbsDiff = 0` | 需要跨 `x86_64` / `aarch64` / `wasm32` 完全逐比特一致的场景 |
| 严苛体积配额发行 | **`.qaa` 听感空间 VBR** | 无 16 kHz 硬截断、高频空气感重建、`QAA-Spatial` 双耳定位保持 | 按固定压缩比（如 `12:1`、`16:1`、`24:1`）控制安装包体积 |

> **在线验证：** 首页的实时 WASM 标本内置了由同一组风铃音频编码而成的无损 `.qaa`、空间 VBR `12×` 与 4 音轨 `.qaab` 固实包，点击即可在浏览器中实测解码耗时与 WebAudio 回放：[打开首页示例](/)。

## 文档导读

### 核心集成指南

- [**TypeScript 与 WebAudio**](/docs/typescript) — 使用 `@quajs/quaaudio` 在浏览器、Node.js 与嵌入式 JS 运行时中编码、零 WASM 验头、解码为 WebAudio `AudioBuffer` 或兜底 WAV。
- [**Rust 与流式解码**](/docs/rust) — 在原生 Rust 宿主与 wgpu/音频线程中使用 `quaaudio` crate、内存受限的 `QaaStreamDecoder` 与带 LRU 缓存的 `SolidBankArchive`。
- [**Quack 资产打包**](/docs/quack) — 通过 `packAudioAssetsIntoSolidBank` 与 `QuaAudioPlugin` 自动分流长短音轨、按语种/目录分片并写入 `QAAR` 透明引用桩。
- [**CLI 工具手册**](/docs/cli) — 使用 `quaaudio` 命令行执行单文件编码/解码、目录打包 `.qaab`、单轨提取与头部/目录检视。

### 算法、性能与参考手册

- [**声学原理与 Cleanroom**](/docs/codec) — 深入 `IntMDCT`、多级空白省略、`QAA-Spatial` 双耳空间建模、3 流解复用 LZ77+rANS 与 Cleanroom 知识产权依据。
- [**性能与音质基准**](/docs/benchmarks) — V2 引擎在 48 kHz 立体声下的实测字节数、FLAC-8 对比及 MP3 / Vorbis / Opus 高频与空间保真对比。
- [**容器与二进制规范**](/docs/formats) — `QAA1`、`QAAB` 与 `QAAR` 的逐字节二进制结构、变长整数编码与 MIME 类型定义。
- [**API 参考总览**](/docs/api) — 全部公开符号手册：[TypeScript API](/docs/api/typescript) 与 [Rust API](/docs/api/rust)。
