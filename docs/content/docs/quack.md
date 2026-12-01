---
title: "Quack 资产打包"
description: "通过 @quajs/quack 与 @quajs/quaaudio/quack 在游戏构建阶段自动分流长短音轨、按目录分片固实打包并生成 QAAR 透明指针。"
image: "/brand/quaaudio.png"
order: 3
---

`@quajs/quaaudio/quack` 让 QuaEngine 的资源打包管线 **Quack**（`@quajs/quack`）可以在不改动任何剧本（`.qs`）或游戏代码音频路径的前提下，自动完成音频转码、跨音轨固实压缩与分片存储。

## 在 `@quajs/quack` 中启用

在项目的 `quack.config.ts` 中直接启用 `solidAudio`：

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

## 延迟感知的双路径分流策略

直接调用 `packAudioAssetsIntoSolidBank(assets, options)`（也是 Quack 内置管线使用的入口）时，它会依据每条音频的时长自动执行差异化打包：

1. **长音轨（`duration >= streamThresholdSeconds`，默认 `15` 秒，如 BGM）**：
   - 独立编码为单轨 `.qaa`（`mimeType = 'audio/x-quaaudio'`），保持原逻辑路径不变；
   - 运行时配合 `QaaStreamDecoder` 做到 `O(1)` 内存流式播放与秒级跳转，避免为了播一首 BGM 而解压整片固实块。
2. **中短音轨（`< 15` 秒，如角色语音与 UI/场景 SFX）**：
   - 按 `(locale, directory, relativePath)` 排序，使同一角色或同一场景目录的台词天然聚合；
   - 按 `maxBankRawBytes`（默认 `8 MiB` 原始 PCM，落盘约 `500 KiB – 1.2 MiB`）自动切分为多个 `.qaab` 分片：`data/__quaaudio__/solid.qaab`、`data/__quaaudio__/solid.0001.qaab`……；
   - 原音频条目路径保留不变（例如 `audio/voice/ch01/001.ogg`），但内容替换为紧凑的 **`QAAR` 引用桩**（`mimeType = 'audio/x-quaaudio-ref'`），指向所属 `.qaab` 分片与 `trackKey`（格式为 `${localePrefix}:${relativePath}`）。

> **提示：** 可将 `streamThresholdSeconds` 设为 `0` 或 `Infinity`，强制将全部音轨统一压入 `.qaab` 分片；或设置 `solidBank: false` 让所有音轨走独立 `.qaa`。

## `QuaAudioPlugin` 单资产插件

如果你的构建流使用自定义资产插件列表（`QuackConfig.plugins`）且只需逐个资产单独转码为 `.qaa`，可以直接挂载 `QuaAudioPlugin`：

```ts
import { QuaAudioPlugin } from '@quajs/quaaudio/quack'

const plugin = new QuaAudioPlugin({
  mode: 'lossy',
  targetRatio: 12,
  rewriteExtension: false, // 默认 false，保持 @PlayBGM('audio/bgm/night.ogg') 路径不变
})
```

## 源格式自动解码与 `ffmpeg` 兜底

`packAudioAssetsIntoSolidBank`、`QuaAudioPlugin` 与 `transcodeAudioBufferToQaa` 原生内置支持 WAV（零外部进程）与已有 `.qaa` 重打包；当输入为 `.ogg`、`.opus`、`.mp3`、`.flac`、`.aac` 或 `.m4a` 等格式时，会自动调用 `ffmpeg` 解码为 24-bit 无损 `pcm_s24le` WAV 再进入 Cleanroom 编码器：

- 优先通过内存管道（`pipe:0` -> `pipe:1`）零磁盘 I/O 解码；
- 当遇到需要随机 seek 才能读取容器头的格式（如 `.m4a`）时，自动回退至临时目录转码并在完成后清理；
- 可通过 `ffmpegBinary` 指定自定义的 `ffmpeg` 可执行路径；若传入模拟占位音频测试，可将 `allowPassthroughOnDecodeError: true` 开启透传。
