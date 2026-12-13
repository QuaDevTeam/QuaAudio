---
title: "Quack 资产打包"
description: "通过 @quajs/quack 与 @quajs/quaaudio/quack 在游戏构建阶段自动分流长短音轨、按目录分片固实打包并生成 QAAR 透明指针。"
image: "/brand/quaaudio.png"
order: 3
---

`@quajs/quaaudio/quack` 将 QuaAudio 接入 QuaEngine 的资源打包工具 Quack（`@quajs/quack`），无需改动剧本（`.qs`）或代码中的音频路径，即可在构建期完成转码、跨音轨固实压缩与分片。

## 在 `@quajs/quack` 中启用

在项目的 `quack.config.ts` 中开启 `solidAudio`：

```ts
import { defineConfig } from '@quajs/quack'

export default defineConfig({
  source: './assets',
  output: './dist/game.qpk',
  format: 'qpk',
  // 默认配置：频谱无损 + 短音轨跨文件 .qaab 固实包 + QAAR 指针
  solidAudio: true,
  // 或者使用指定目标压缩比的听感空间 VBR：
  // solidAudio: { mode: 'lossy', targetRatio: 12 },
})
```

离线打包可将下列 `solidAudio` 变量传给上面的配置。该档位同时用于独立文件和固实分片。

```ts
import type { QuaAudioQuackOptions } from '@quajs/quaaudio/quack'

const solidAudio: QuaAudioQuackOptions = { mode: 'lossless', compressionLevel: 'high' }
```

## 音轨分流与固实分片

`packAudioAssetsIntoSolidBank(assets, options)`（Quack 内置管线使用的入口）按音频时长将资源分流处理：

1. 长音轨（`duration >= streamThresholdSeconds`，默认 `15` 秒，如 BGM）：
   - 独立编码为单轨 `.qaa`（`mimeType = 'audio/x-quaaudio'`），保持原逻辑路径不变；
   - 运行时通过 `QaaStreamDecoder` 按簇流式播放与定位，避免整块解压带来的峰值内存。
2. 中短音轨（`< 15` 秒，如角色语音与音效）：
   - 按 `(locale, directory, relativePath)` 排序，使同一角色或场景的台词集中排布；
   - 按 `maxBankRawBytes`（默认 `8 MiB` 原始 PCM，落盘约 `500 KiB – 1.2 MiB`）切分为多个 `.qaab` 分片：`data/__quaaudio__/solid.qaab`、`data/__quaaudio__/solid.0001.qaab` 等；
   - 原音频路径保留不变（例如 `audio/voice/ch01/001.ogg`），内容替换为紧凑的 `QAAR` 引用桩（`mimeType = 'audio/x-quaaudio-ref'`），指向所属 `.qaab` 分片与 `trackKey`（格式为 `${localePrefix}:${relativePath}`）。

将 `streamThresholdSeconds` 设为 `0` 或 `Infinity` 可强制将全部音轨统一压入 `.qaab` 分片；设置 `solidBank: false` 则全部输出为独立 `.qaa`。

## `QuaAudioPlugin` 单资产插件

若构建流使用自定义资产插件列表（`QuackConfig.plugins`）且只需逐个资产单独转码为 `.qaa`，可直接挂载 `QuaAudioPlugin`：

```ts
import { QuaAudioPlugin } from '@quajs/quaaudio/quack'

const plugin = new QuaAudioPlugin({
  mode: 'lossy',
  targetRatio: 12,
  rewriteExtension: false, // 默认 false，保持 @PlayBGM('audio/bgm/night.ogg') 路径不变
})
```

## 源格式解码与 `ffmpeg` 回退

`packAudioAssetsIntoSolidBank`、`QuaAudioPlugin` 与 `transcodeAudioBufferToQaa` 原生支持 WAV（无外部进程）与已有 `.qaa` 重打包；输入为 `.ogg`、`.opus`、`.mp3`、`.flac`、`.aac` 或 `.m4a` 时，会调用 `ffmpeg` 解码为 24-bit 无损 `pcm_s24le` WAV 后再编码：

- 优先通过内存管道（`pipe:0` -> `pipe:1`）解码，减少磁盘 I/O；
- 遇到需要随机 seek 读取容器头的格式（如 `.m4a`）时，自动回退至临时文件转码并在完成后清理；
- 可通过 `ffmpegBinary` 指定自定义的 `ffmpeg` 可执行路径；测试中使用占位音频字节时，可开启 `allowPassthroughOnDecodeError: true` 原样透传。
