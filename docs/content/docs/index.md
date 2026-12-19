---
title: "QuaAudio 开发手册"
description: "了解 QuaAudio 的 Cleanroom 架构、双层固实化设计，以及如何在 TypeScript、Rust 与 Quack 中集成音频编解码能力。"
image: "/brand/quaaudio.png"
order: 0
---

QuaAudio（`@quajs/quaaudio` / `quaaudio`）是一套面向 QuaEngine 编写的 Cleanroom 音频编解码器与双层固实音频包系统。核心内核使用纯 Rust 实现，同一套定点与浮点管线编译为原生 Rust 库、独立 CLI 以及内嵌于 npm 包中的 WebAssembly 模块。

## 编码路径与容器结构

编码管线接收原始 PCM、WAV 或经 `ffmpeg` 转码的源音频（`.ogg` / `.mp3` / `.flac` / `.m4a`），提供两种编码模式：

- 无损（默认，`mode: 'lossless'`）：基于自适应线性预测与上下文建模 rANS，在任意采样率下逐比特还原 8/16/24/32-bit 整数与 32-bit 浮点 PCM。
- 听感空间 VBR（`mode: 'lossy'`，指定 `targetRatio`）：基于全频带 MDCT、Bark/Terhardt 掩蔽与 `QAA-Spatial` 双耳建模，按指定压缩比控制体积。

输出按时长与使用方式分为两层容器：单轨可定位的 `.qaa`（`QAA1`，按 64 帧、48 kHz 下约 1.36 秒拆簇并分解为 `meta`/`quot`/`micro` 三流固实压缩），以及跨音轨固实包 `.qaab`（经 32 频带 Bark 声学指纹 TSP 重排并带 LBG 包络码本与 1 MiB 固实窗口）配合 `QAAR` 逻辑引用桩。

## 模式与容器选型

| 场景 | 推荐形态 | 核心特性 | 适用时机 |
| --- | --- | --- | --- |
| 角色台词、UI 音效、短循环 | 固实 `.qaab` + `QAAR` 指针 | 声学指纹 TSP 聚类、共享 LBG 包络码本、1 MiB 跨文件固实词典 | 资产打包默认方案（`< 15s` 短音频自动进入 `.qaab` 分片） |
| 长篇背景音乐（BGM） | 独立 `.qaa`（无损或 VBR） | `O(1)` 内存 `QaaStreamDecoder` 按簇流式解码、`O(log C)` 采样级定位 | `>= 15s` 长音轨，避免整包解压带来的峰值内存 |
| 归档与母带交付 | `.qaa` 无损（默认） | 自适应分块 LPC（最高 32 阶）+ 立体声去相关 + 上下文建模 rANS、`maxAbsDiff = 0` | 需要跨 `x86_64` / `aarch64` / `wasm32` 逐比特一致的场景 |
| 体积受限发行 | `.qaa` 听感空间 VBR | 无 16 kHz 硬截断、高频空气感重建、`QAA-Spatial` 双耳定位保持 | 按固定压缩比（`12:1`、`16:1`、`24:1` 等）控制包体 |

也可以直接在[首页在线示例](/)通过浏览器 WASM 实时解码并试听风铃音频的无损 `.qaa`、空间 VBR `12×` 与 4 音轨 `.qaab` 固实包。

## 文档导读

### 核心集成指南

- [TypeScript 与 WebAudio](/docs/typescript)：在浏览器、Node.js 与嵌入式 JS 运行时中编码、零 WASM 验头，以及解码为 WebAudio `AudioBuffer` 或 WAV。
- [Rust 与流式解码](/docs/rust)：在原生 Rust 中使用 `quaaudio` crate、`QaaStreamDecoder` 分簇流式解码器与带 LRU 缓存的 `SolidBankArchive`。
- [Quack 资产打包](/docs/quack)：通过 `packAudioAssetsIntoSolidBank` 与 `QuaAudioPlugin` 自动分流长短音轨、按语种/目录分片并写回 `QAAR` 引用桩。
- [CLI 工具手册](/docs/cli)：使用 `quaaudio` 命令行完成单文件编解码、目录打包 `.qaab`、单轨提取与元数据查看。

### 算法、性能与参考手册

- [声学原理与 Cleanroom](/docs/codec)：时域无损编码、版本 1 `IntMDCT` 编码器、`QAA-Spatial` 双耳空间建模、3 流解复用 LZ77+rANS 与 Cleanroom 依据。
- [性能与音质基准](/docs/benchmarks)：48 kHz 立体声下的实测字节数、FLAC-8 对比，以及与 MP3 / Vorbis / Opus 的高频和空间指标对比。
- [容器与二进制规范](/docs/formats)：`QAA1`、`QAAB` 与 `QAAR` 的逐字节二进制布局、变长整数编码与 MIME 类型定义。
- [API 参考总览](/docs/api)：[TypeScript API](/docs/api/typescript) 与 [Rust API](/docs/api/rust) 的公开符号清单。
