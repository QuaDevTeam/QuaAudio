---
title: "TypeScript / WASM API Reference"
navTitle: "TypeScript API"
description: "Complete function signatures, option defaults, and return types across every @quajs/quaaudio subpath."
image: "/brand/quaaudio.png"
order: 1
---

All signatures below correspond to `@quajs/quaaudio` `0.1.0` (`engines.node >= 20.0.0`).

## Root entry (`@quajs/quaaudio`)

`QuaAudioEncodeOptions.compressionLevel` and `QuaAudioQuackOptions.compressionLevel` accept `'standard'` (default) or `'high'`. High tries more lossless predictors and allows smaller VBR files even when that increases the distance from the target ratio. Both levels use the same quantized VBR samples.

Re-exports all symbols from `@quajs/quaaudio/header` alongside WASM-backed codecs:

### `initQuaAudioWasm` / `getQuaAudioWasmSync`

```ts
export async function initQuaAudioWasm(): Promise<QuaAudioWasmExports>
export function getQuaAudioWasmSync(): QuaAudioWasmExports
```

Initializes and memoizes the embedded cleanroom WebAssembly codec instance.

### `encodeWavToQuaAudio`

```ts
export async function encodeWavToQuaAudio(
  wavBytes: Uint8Array,
  options?: QuaAudioEncodeOptions,
): Promise<Uint8Array>
```

Encodes a RIFF/WAVE byte buffer into `.qaa`. Defaults to `mode: 'lossless'`, `solid: true`, and `targetRatio: 8.0` when `mode === 'lossy'`.

### `encodePcmToQuaAudio`

```ts
export async function encodePcmToQuaAudio(
  pcm: Float32Array | Int32Array | Int16Array,
  options: QuaAudioEncodeOptions & { sampleRate: number, channels: number },
): Promise<Uint8Array>
```

Encodes interleaved PCM into `.qaa`. In lossless mode, `Int32Array` defaults to `'int24'` and `Int16Array` defaults to `'int16'`; in lossy mode, omitted `precision` defaults to `'int16'`.

### `decodeQuaAudio`

```ts
export async function decodeQuaAudio(qaaBytes: Uint8Array): Promise<DecodedQuaAudio>
```

Decodes a standalone `.qaa` payload into `DecodedQuaAudio`:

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
  exactPcmI32?: Int32Array // Populated for lossless tracks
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
  solidChunkBudgetBytes?: number, // Defaults to 512 * 1024 (512 KiB)
  compressionLevel?: QuaAudioCompressionLevel,
): Promise<Uint8Array>

export async function decodeSolidBankTrack(
  bankBytes: Uint8Array,
  trackKey: string,
): Promise<DecodedQuaAudio>

export async function unmountSolidBank(bankBytes: Uint8Array): Promise<void>
```

`decodeSolidBankTrack` mounts `bankBytes` into WASM's 4-slot bounded LRU bank cache via `WeakMap`; `unmountSolidBank` releases the cached handle immediately.

### `encodeDecodedToWav`

```ts
export function encodeDecodedToWav(decoded: DecodedQuaAudio): Uint8Array
```

Serializes `DecodedQuaAudio` back to standard RIFF/WAVE (`8`/`16`/`24`-bit integer PCM or IEEE Float32).

## Playback-only WASM

For playback, `@quajs/quaaudio/decoder` exports `decodeQuaAudio`, `decodeSolidBankTrack`, `unmountSolidBank`, `encodeDecodedToWav` and the `DecodedQuaAudio` type. The `/web-audio` and `/assets` adapters use this decoder too.

## Zero-WASM header utilities (`@quajs/quaaudio/header`)

### Constants

- `QAA_MAGIC = 'QAA1'`, `QAAB_MAGIC = 'QAAB'`, `QAAR_MAGIC = 'QAAR'`
- `QAA_MIME_TYPE = 'audio/x-quaaudio'`, `QAAB_MIME_TYPE = 'application/x-quaaudio-bank'`, `QAAR_MIME_TYPE = 'audio/x-quaaudio-ref'`

### Inspection & builders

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

## WebAudio integration (`@quajs/quaaudio/web-audio`)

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

For `QAAR` stubs, `decodeQuaAudioToAudioBuffer` strips the leading `data/` prefix from `ptr.bankPath` before invoking `loadBankBytes`.

## Legacy WAV fallback (`@quajs/quaaudio/assets`)

```ts
export interface QuaAudioAssetResolveOptions {
  loadDataAsset?: (dataAssetName: string) => Promise<Uint8Array>
}

export async function resolveQuaAudioToWavBytes(
  bytes: Uint8Array,
  options?: QuaAudioAssetResolveOptions,
): Promise<Uint8Array>
```

Resolves `.qaa` or `QAAR` payloads into RIFF/WAVE bytes; non-QuaAudio inputs are returned unchanged.

## Quack bundler pipeline (`@quajs/quaaudio/quack`)

- `QUA_AUDIO_SOLID_BANK_NAME = '__quaaudio__/solid.qaab'`
- `QUA_AUDIO_SOLID_BANK_RELATIVE_PATH = 'data/__quaaudio__/solid.qaab'`
- `formatSolidBankShardName(shardIndex: number): string`
- `decodeSourceAudioToWavBytes(buffer, extensionHint?, ffmpegBinary?): Promise<Uint8Array>`
- `transcodeAudioBufferToQaa(input, options?): Promise<{ buffer: Buffer, info: QuaAudioHeaderInfo }>`
- `packAudioAssetsIntoSolidBank<T extends QuackAssetLike>(assets: readonly T[], options?: QuaAudioQuackOptions): Promise<T[]>`
- `class QuaAudioPlugin` (`processAsset(context: QuackAssetContextLike): Promise<void>`)

`QuaAudioQuackOptions` defaults: `enabled = true`, `solidBank = true`, `solidChunkBudgetBytes = 524288` (512 KiB), `streamThresholdSeconds = 15`, `maxBankRawBytes = 8388608` (8 MiB), `allowPassthroughOnDecodeError = false`, `rewriteExtension = false`, `ffmpegBinary = 'ffmpeg'`.
