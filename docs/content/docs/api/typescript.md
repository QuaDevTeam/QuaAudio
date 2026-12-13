---
title: "TypeScript / WASM API 参考"
navTitle: "TypeScript API"
description: "@quajs/quaaudio 全部五个 ESM 入口的精确类型签名、选项说明与返回值。"
image: "/brand/quaaudio.png"
order: 1
---

以下签名对应 `@quajs/quaaudio` `0.1.0`（要求 Node.js `>= 20.0.0`）。

## 核心入口（`@quajs/quaaudio`）

`QuaAudioEncodeOptions.compressionLevel` 和 `QuaAudioQuackOptions.compressionLevel` 可选 `'standard'`（默认）或 `'high'`。高压缩档额外尝试无损预测器，允许 VBR 文件在偏离目标压缩比时继续缩小。两档使用相同的 VBR 量化结果。

重导出 `@quajs/quaaudio/header` 全部符号及以下 WASM 编解码函数：

### `initQuaAudioWasm` / `getQuaAudioWasmSync`

```ts
export async function initQuaAudioWasm(): Promise<QuaAudioWasmExports>
export function getQuaAudioWasmSync(): QuaAudioWasmExports
```

初始化或同步获取已缓存的内嵌 Cleanroom WASM 实例（多次调用幂等）。

### `encodeWavToQuaAudio`

```ts
export async function encodeWavToQuaAudio(
  wavBytes: Uint8Array,
  options?: QuaAudioEncodeOptions,
): Promise<Uint8Array>
```

将 RIFF/WAVE 字节流编码为 `.qaa`。默认 `mode: 'lossless'`、`solid: true`、`targetRatio: 8.0`（VBR 模式）。

### `encodePcmToQuaAudio`

```ts
export async function encodePcmToQuaAudio(
  pcm: Float32Array | Int32Array | Int16Array,
  options: QuaAudioEncodeOptions & { sampleRate: number, channels: number },
): Promise<Uint8Array>
```

将交错 PCM 采样编码为 `.qaa`。无损模式下 `Int32Array` 默认按 `'int24'`、`Int16Array` 按 `'int16'`；有损模式下未传 `precision` 时默认记录 `'int16'`。

### `decodeQuaAudio`

```ts
export async function decodeQuaAudio(qaaBytes: Uint8Array): Promise<DecodedQuaAudio>
```

解码单轨 `.qaa` 载荷，返回 `DecodedQuaAudio`：

```ts
export interface DecodedQuaAudio {
  sampleRate: number
  channels: number
  totalSamples: number
  durationSeconds: number
  mode: QuaAudioMode // 'lossless' | 'lossy'
  precision: QuaAudioSamplePrecision // 'int8' | 'int16' | 'int24' | 'float32'
  interleavedF32: Float32Array
  channelData: Float32Array[]
  exactPcmI32?: Int32Array // 仅 lossless 模式存在
}
```

### `buildSolidBankFromWavs` / `decodeSolidBankTrack` / `unmountSolidBank`

```ts
export interface SolidBankTrackWavInput {
  key: string
  wavBytes: Uint8Array
  mode?: QuaAudioMode
  targetRatio?: number
}

export async function buildSolidBankFromWavs(
  tracks: readonly SolidBankTrackWavInput[],
  solidChunkBudgetBytes?: number, // 默认 512 * 1024 (512 KiB)
  compressionLevel?: QuaAudioCompressionLevel,
): Promise<Uint8Array>

export async function decodeSolidBankTrack(
  bankBytes: Uint8Array,
  trackKey: string,
): Promise<DecodedQuaAudio>

export async function unmountSolidBank(bankBytes: Uint8Array): Promise<void>
```

`decodeSolidBankTrack` 通过内部 4 槽位 LRU 自动挂载 `bankBytes`；`unmountSolidBank` 主动释放对应的 WASM 句柄内存。

### `encodeDecodedToWav`

```ts
export function encodeDecodedToWav(decoded: DecodedQuaAudio): Uint8Array
```

将 `DecodedQuaAudio` 还原写入标准 RIFF/WAVE 字节缓冲区（支持 8 / 16 / 24-bit PCM 及 IEEE Float32）。

## 仅回放 WASM

回放入口 `@quajs/quaaudio/decoder` 导出 `decodeQuaAudio`、`decodeSolidBankTrack`、`unmountSolidBank`、`encodeDecodedToWav` 和 `DecodedQuaAudio` 类型。`/web-audio` 与 `/assets` 也使用这个解码器。

## 零 WASM 头部模块（`@quajs/quaaudio/header`）

### 常量与魔数

- `QAA_MAGIC = 'QAA1'`、`QAAB_MAGIC = 'QAAB'`、`QAAR_MAGIC = 'QAAR'`
- `QAA_MIME_TYPE = 'audio/x-quaaudio'`、`QAAB_MIME_TYPE = 'application/x-quaaudio-bank'`、`QAAR_MIME_TYPE = 'audio/x-quaaudio-ref'`

### 识别与解析函数

```ts
export function isQuaAudio(bytes: Uint8Array): boolean
export function isQuaAudioBank(bytes: Uint8Array): boolean
export function isQuaAudioPointer(bytes: Uint8Array): boolean
export function isQuaAudioPayload(bytes: Uint8Array): boolean

export function inspectQuaAudio(bytes: Uint8Array): QuaAudioHeaderInfo
export function parseQuaAudioPointer(bytes: Uint8Array): QuaAudioPointerInfo
export function createQuaAudioPointer(info: Omit<QuaAudioPointerInfo, 'durationSeconds'>): Uint8Array
export function precisionToCode(p?: QuaAudioSamplePrecision): number
export function codeToPrecision(code: number): QuaAudioSamplePrecision
```

## WebAudio 集成（`@quajs/quaaudio/web-audio`）

```ts
export interface AudioBufferFactoryContext {
  createBuffer: (numberOfChannels: number, length: number, sampleRate: number) => AudioBuffer
}
export type SolidBankLoader = (bankDataAssetPath: string) => Promise<Uint8Array>

export function createAudioBufferFromDecoded(
  context: AudioBufferFactoryContext,
  decoded: DecodedQuaAudio,
): AudioBuffer

export async function decodeQuaAudioToAudioBuffer(
  context: AudioBufferFactoryContext,
  bytes: Uint8Array,
  loadBankBytes?: SolidBankLoader,
): Promise<AudioBuffer>
```

当 `bytes` 为 `QAAR` 引用桩时，`decodeQuaAudioToAudioBuffer` 会剥离 `ptr.bankPath` 开头的 `data/` 前缀后调用 `loadBankBytes` 并按 `ptr.trackKey` 解码。

## 旧宿主 WAV 还原（`@quajs/quaaudio/assets`）

```ts
export interface QuaAudioAssetResolveOptions {
  loadDataAsset?: (dataAssetName: string) => Promise<Uint8Array>
}

export async function resolveQuaAudioToWavBytes(
  bytes: Uint8Array,
  options?: QuaAudioAssetResolveOptions,
): Promise<Uint8Array>
```

若传入的既非 `.qaa` 也非 `QAAR`，直接原样返回 `bytes`。

## Quack 资产打包管线（`@quajs/quaaudio/quack`）

- `QUA_AUDIO_SOLID_BANK_NAME = '__quaaudio__/solid.qaab'`
- `QUA_AUDIO_SOLID_BANK_RELATIVE_PATH = 'data/__quaaudio__/solid.qaab'`
- `formatSolidBankShardName(shardIndex: number): string`
- `decodeSourceAudioToWavBytes(buffer, extensionHint?, ffmpegBinary?): Promise<Uint8Array>`
- `transcodeAudioBufferToQaa(input, options?): Promise<{ buffer: Buffer, info: QuaAudioHeaderInfo }>`
- `packAudioAssetsIntoSolidBank<T extends QuackAssetLike>(assets: readonly T[], options?: QuaAudioQuackOptions): Promise<T[]>`
- `class QuaAudioPlugin`（`processAsset(context: QuackAssetContextLike): Promise<void>`）

`QuaAudioQuackOptions` 默认值：`enabled = true`、`solidBank = true`、`solidChunkBudgetBytes = 524288`（512 KiB）、`streamThresholdSeconds = 15`、`maxBankRawBytes = 8388608`（8 MiB）、`allowPassthroughOnDecodeError = false`、`rewriteExtension = false`、`ffmpegBinary = 'ffmpeg'`。
