import { QUAAUDIO_WASM_BASE64, QUAAUDIO_WASM_BYTE_LENGTH } from './wasm-binary.generated.js'
import type { QuaAudioDecoderExports } from './wasm-shared.js'
import { decodeBase64Universal } from './wasm-shared.js'

export interface QuaAudioWasmExports extends QuaAudioDecoderExports {
  qaa_encode_lossless_pcm_i32: (
    pcmPtr: number,
    sampleValuesLen: number,
    channels: number,
    sampleRate: number,
    precisionCode: number,
    solidClusters: number,
  ) => number
  qaa_encode_lossless_pcm_i32_with_level: (
    ...args: [...Parameters<QuaAudioWasmExports['qaa_encode_lossless_pcm_i32']>, level: number]
  ) => number
  qaa_encode_lossy_pcm_f32: (
    pcmPtr: number,
    sampleValuesLen: number,
    channels: number,
    sampleRate: number,
    precisionCode: number,
    targetRatio: number,
    solidClusters: number,
  ) => number
  qaa_encode_lossy_pcm_f32_with_level: (
    ...args: [...Parameters<QuaAudioWasmExports['qaa_encode_lossy_pcm_f32']>, level: number]
  ) => number
  qaa_encode_lossy_quality_pcm_f32_with_level: (
    pcmPtr: number,
    sampleValuesLen: number,
    channels: number,
    sampleRate: number,
    precisionCode: number,
    quality: number,
    solidClusters: number,
    level: number,
  ) => number
  qaa_encode_wav_bytes: (
    wavPtr: number,
    wavLen: number,
    mode: number,
    targetRatio: number,
    solidClusters: number,
  ) => number
  qaa_encode_wav_bytes_with_level: (
    ...args: [...Parameters<QuaAudioWasmExports['qaa_encode_wav_bytes']>, level: number]
  ) => number
  qaa_encode_wav_bytes_resampled: (
    wavPtr: number,
    wavLen: number,
    mode: number,
    targetRatio: number,
    solidClusters: number,
    level: number,
    dstSampleRate: number,
    dstChannels: number,
  ) => number
  qaa_resample_pcm_f32: (
    pcmPtr: number,
    sampleValuesLen: number,
    srcChannels: number,
    dstChannels: number,
    srcSampleRate: number,
    dstSampleRate: number,
  ) => number
  qaa_resample_wav_bytes: (
    wavPtr: number,
    wavLen: number,
    dstSampleRate: number,
    dstChannels: number,
  ) => number
  qaa_build_solid_bank_from_wavs: (
    packedPtr: number,
    packedLen: number,
    chunkBudget: number,
  ) => number
  qaa_build_solid_bank_from_wavs_with_level: (
    ...args: [...Parameters<QuaAudioWasmExports['qaa_build_solid_bank_from_wavs']>, level: number]
  ) => number
}

let cachedExports: QuaAudioWasmExports | undefined
let pendingInit: Promise<QuaAudioWasmExports> | undefined
let cachedWasmBytes: Uint8Array | undefined

export function getQuaAudioWasmBytes(): Uint8Array {
  if (!cachedWasmBytes) {
    cachedWasmBytes = decodeBase64Universal(QUAAUDIO_WASM_BASE64, QUAAUDIO_WASM_BYTE_LENGTH)
  }
  return cachedWasmBytes
}

/**
 * Initialize the cleanroom QuaAudio WebAssembly codec asynchronously.
 * Safe to call multiple times; memoizes the compiled instance.
 */
export async function initQuaAudioWasm(): Promise<QuaAudioWasmExports> {
  if (cachedExports) {
    return cachedExports
  }
  if (!pendingInit) {
    pendingInit = (async () => {
      const bytes = getQuaAudioWasmBytes()
      const copy = new Uint8Array(bytes.byteLength)
      copy.set(bytes)
      const instantiated = await WebAssembly.instantiate(copy.buffer, {})
      cachedExports = instantiated.instance.exports as QuaAudioWasmExports
      return cachedExports
    })()
  }
  return pendingInit
}

/**
 * Obtain the initialized WASM exports synchronously when supported (Node.js / Worker),
 * or return the already-initialized browser instance.
 */
export function getQuaAudioWasmSync(): QuaAudioWasmExports {
  if (cachedExports) {
    return cachedExports
  }
  const bytes = getQuaAudioWasmBytes()
  const copy = new Uint8Array(bytes.byteLength)
  copy.set(bytes)
  const mod = new WebAssembly.Module(copy.buffer)
  const instance = new WebAssembly.Instance(mod, {})
  cachedExports = instance.exports as QuaAudioWasmExports
  return cachedExports
}
