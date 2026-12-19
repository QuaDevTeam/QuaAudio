---
title: "TypeScript 与 WebAudio"
description: "在浏览器、Node.js 与嵌入式 JS 运行时中使用 @quajs/quaaudio 编码、检视容器头并解码到 WebAudio AudioBuffer。"
image: "/brand/quaaudio.png"
order: 1
---

`@quajs/quaaudio` 将编译好的 Cleanroom WebAssembly 编解码引擎以 Base64 内联在模块内（`src/wasm-binary.generated.ts`），无需额外配置 `.wasm` 静态文件或 Fetch 路径，可直接用于浏览器、Node.js（`>= 20.0.0`）、Cloudflare Workers 与 QuickJS 隔离域。完整参数签名与返回类型见 [TypeScript API 参考](/docs/api/typescript)。

## 安装与子路径导入

```sh
pnpm add @quajs/quaaudio
```

包内按运行环境划分为六个 ESM 入口。

| 入口 | 运行环境 | 核心能力 |
| --- | --- | --- |
| `@quajs/quaaudio` | 浏览器 / Node / Worker | PCM/WAV 编解码、`.qaab` 固实包构建与挂载解码、Header 检查 |
| `@quajs/quaaudio/decoder` | 浏览器 / Node / Worker | 仅解码 WASM，支持单轨和固实包回放 |
| `@quajs/quaaudio/web-audio` | 浏览器 WebAudio | 将 `.qaa` 或 `QAAR` 指针直接解码为 32-bit float `AudioBuffer` |
| `@quajs/quaaudio/assets` | 通用 JS / 旧宿主 | 按需将 `.qaa` 或 `QAAR` 资产还原为标准 RIFF/WAVE 字节流 |
| `@quajs/quaaudio/quack` | Node.js 构建管线 | Quack 资产打包器 `packAudioAssetsIntoSolidBank` 与 `QuaAudioPlugin` |
| `@quajs/quaaudio/header` | 极简 JS / QuickJS | 零 WASM、无全局构造依赖的容器魔数识别与 48 字节头部解析 |

## 编码 PCM 与 WAV

离线编码时，可给 `encodePcmToQuaAudio` 或 `encodeWavToQuaAudio` 传入 `compressionLevel: 'high'`。构建固实包可用 `buildSolidBankFromWavs(tracks, undefined, 'high')` 保留默认分块预算。省略档位时使用 `'standard'`。

### 编码原始 PCM 缓冲区

`encodePcmToQuaAudio` 支持 `Int16Array`、`Int32Array` 与 `Float32Array` 交错采样，默认采用无损模式并逐比特还原输入。未指定 `precision` 时，`Int16Array` 采用 `'int16'`，`Int32Array` 采用 `'int24'`，无损模式下的 `Float32Array` 采用 `'float32'`，保留每个浮点数的位模式（包括 `NaN`、无穷与 `-0`）。完整 32-bit 整数请使用 `'int32'`。为 `Float32Array` 指定整数 `precision` 时，会先把 `[-1, 1]` 量化到该位深。`encodeWavToQuaAudio` 保持 WAV 自身的格式：8/16/24/32-bit 整数或 32-bit 浮点。

```ts
import { decodeQuaAudio, encodePcmToQuaAudio } from '@quajs/quaaudio'

// 默认无损（逐比特还原）
const losslessQaa = await encodePcmToQuaAudio(pcmInt16, {
  sampleRate: 48000,
  channels: 2,
})

// 听感空间 VBR：指定目标压缩比（例如 12:1）
const lossyQaa = await encodePcmToQuaAudio(pcmFloat32, {
  sampleRate: 48000,
  channels: 2,
  mode: 'lossy',
  targetRatio: 12,
  precision: 'int16',
})

const decoded = await decodeQuaAudio(losslessQaa)
// 无损模式下 exactPcmI32 与原始采样完全一致（'float32' 为 IEEE-754 位模式）；
// encodeDecodedToWav 按原始格式写回 WAV
```

### 直接编码 WAV 与构建固实包

已有标准 RIFF/WAVE 字节流时可直接调用 `encodeWavToQuaAudio`，或通过 `buildSolidBankFromWavs` 将多条 WAV 打包为 `.qaab` 固实音频包：

```ts
import {
  buildSolidBankFromWavs,
  decodeSolidBankTrack,
  encodeWavToQuaAudio,
} from '@quajs/quaaudio'

const qaa = await encodeWavToQuaAudio(wavBytes, { mode: 'lossless' })

const bankBytes = await buildSolidBankFromWavs([
  { key: 'voice/ch01/001.wav', wavBytes: clip1Wav, mode: 'lossless' },
  { key: 'voice/ch01/002.wav', wavBytes: clip2Wav, mode: 'lossless' },
])

const line1 = await decodeSolidBankTrack(bankBytes, 'voice/ch01/001.wav')
```

## WASM 固实包 LRU 缓存句柄

重复解码同一个 `.qaab` 固实包时，`decodeSolidBankTrack(bankBytes, trackKey)` 会以 `bankBytes` 对象引用为键，通过 `WeakMap` 将该固实包挂载到 WASM 引擎内置的 4 槽位有界 LRU 句柄表中：

- 首次访问时复制并校验整个 `.qaab` 的 CRC-32 与解压索引目录；
- 后续读取同一实例的其他音轨时仅传输 `trackKey` 字符串；
- 若超过 4 个同时挂载包触发 WASM LRU 驱逐（内部返回 `-2`），JS 包装层会自动重新挂载并重试；
- 当资产包或场景卸载时，可调用 `await unmountSolidBank(bankBytes)` 立即释放 WASM 内存。

## 在浏览器中解码并播放（WebAudio）

`@quajs/quaaudio/web-audio` 中的 `decodeQuaAudioToAudioBuffer` 直接解码为 32-bit float `AudioBuffer`，绕过浏览器 `<audio>` 解码器的高频低通与强制重采样，同时支持独立 `.qaa` 音轨与 `QAAR` 固实指针：

```ts
import { decodeQuaAudioToAudioBuffer } from '@quajs/quaaudio/web-audio'

async function playAsset(
  audioCtx: AudioContext,
  assetBytes: Uint8Array,
  loadBankAsset: (bankAssetName: string) => Promise<Uint8Array>,
) {
  const audioBuffer = await decodeQuaAudioToAudioBuffer(
    audioCtx,
    assetBytes,
    loadBankAsset, // 仅当 assetBytes 为 QAAR 指针时调用，传入去除 'data/' 前缀的路径
  )

  const source = audioCtx.createBufferSource()
  source.buffer = audioBuffer
  source.connect(audioCtx.destination)
  source.start()
  return source
}
```

对于只接收标准 WAV 字节流的旧宿主环境（例如通过 Blob URL 挂载 `<audio>` 元素），可使用 `@quajs/quaaudio/assets` 的 `resolveQuaAudioToWavBytes` 将 `.qaa` 或 `QAAR` 载荷转换为 WAV，非 QuaAudio 字节则原样返回：

```ts
import { resolveQuaAudioToWavBytes } from '@quajs/quaaudio/assets'

const wavBytes = await resolveQuaAudioToWavBytes(assetBytes, {
  loadDataAsset: name => qpkBundle.readData(name),
})
```

## 零 WASM 检视头部与格式识别

`@quajs/quaaudio/header`（也从主入口重导出）基于纯 JavaScript `DataView` 实现，不触发 WASM 实例化，且延迟到实际进行 UTF-8 编解码时才创建 `TextEncoder` / `TextDecoder`，可用于裁剪掉 Web Encoding API 的轻量 QuickJS 环境：

```ts
import {
  inspectQuaAudio,
  isQuaAudio,
  isQuaAudioBank,
  isQuaAudioPointer,
  parseQuaAudioPointer,
} from '@quajs/quaaudio/header'

if (isQuaAudio(bytes)) {
  const info = inspectQuaAudio(bytes)
  console.log(info.mode, info.sampleRate, info.leadingSilentSamples)
} else if (isQuaAudioPointer(bytes)) {
  const ptr = parseQuaAudioPointer(bytes)
  console.log(ptr.bankPath, ptr.trackKey, ptr.durationSeconds)
}
```
