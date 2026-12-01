import { QUAAUDIO_WASM_BASE64, QUAAUDIO_WASM_BYTE_LENGTH } from './wasm-binary.generated.js'

export interface QuaAudioWasmExports extends WebAssembly.Exports {
  memory: WebAssembly.Memory
  qaa_alloc: (len: number) => number
  qaa_dealloc: (ptr: number, cap: number) => void
  qaa_last_bytes_ptr: () => number
  qaa_last_bytes_len: () => number
  qaa_last_f32_ptr: () => number
  qaa_last_f32_len: () => number
  qaa_last_i32_ptr: () => number
  qaa_last_i32_len: () => number
  qaa_last_has_exact_i32: () => number
  qaa_last_sample_rate: () => number
  qaa_last_channels: () => number
  qaa_last_total_samples_lo: () => number
  qaa_last_total_samples_hi: () => number
  qaa_last_mode: () => number
  qaa_last_precision: () => number
  qaa_last_error_ptr: () => number
  qaa_last_error_len: () => number
  qaa_encode_lossless_pcm_i32: (
    pcmPtr: number,
    sampleValuesLen: number,
    channels: number,
    sampleRate: number,
    precisionCode: number,
    solidClusters: number,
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
  qaa_encode_wav_bytes: (
    wavPtr: number,
    wavLen: number,
    mode: number,
    targetRatio: number,
    solidClusters: number,
  ) => number
  qaa_inspect_header: (ptr: number, len: number) => number
  qaa_decode_bytes: (ptr: number, len: number) => number
  qaa_decode_bank_track: (
    bankPtr: number,
    bankLen: number,
    keyPtr: number,
    keyLen: number,
  ) => number
  qaa_mount_bank: (bankPtr: number, bankLen: number) => number
  qaa_unmount_bank: (bankId: number) => void
  qaa_decode_mounted_bank_track: (
    bankId: number,
    keyPtr: number,
    keyLen: number,
  ) => number
  qaa_build_solid_bank_from_wavs: (
    packedPtr: number,
    packedLen: number,
    chunkBudget: number,
  ) => number
}

let cachedExports: QuaAudioWasmExports | undefined
let pendingInit: Promise<QuaAudioWasmExports> | undefined
let cachedWasmBytes: Uint8Array | undefined

function decodeBase64Universal(b64: string, expectedLength: number): Uint8Array {
  const g = globalThis as { Buffer?: { from?: (s: string, enc: string) => Uint8Array } }
  if (g.Buffer && typeof g.Buffer.from === 'function') {
    const buf = g.Buffer.from(b64, 'base64')
    return new Uint8Array(buf.buffer, buf.byteOffset, buf.byteLength)
  }
  const bin = atob(b64)
  const out = new Uint8Array(bin.length || expectedLength)
  for (let i = 0; i < bin.length; i++) {
    out[i] = bin.charCodeAt(i)
  }
  return out
}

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
