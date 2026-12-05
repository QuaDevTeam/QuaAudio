import type {
  QuaAudioEncodeOptions,
  QuaAudioHeaderInfo,
  QuaAudioMode,
  QuaAudioPointerInfo,
  QuaAudioSamplePrecision,
} from './header.js'
import type { QuaAudioWasmExports } from './wasm-loader.js'
import {
  codeToPrecision,
  createQuaAudioPointer,
  inspectQuaAudio,
  isQuaAudio,
  isQuaAudioBank,
  isQuaAudioPayload,
  isQuaAudioPointer,
  parseQuaAudioPointer,
  precisionToCode,
  QAA_MAGIC,
  QAA_MIME_TYPE,
  QAAB_MAGIC,
  QAAB_MIME_TYPE,
  QAAR_MAGIC,
  QAAR_MIME_TYPE,
} from './header.js'
import { getQuaAudioWasmSync, initQuaAudioWasm } from './wasm-loader.js'

export {
  createQuaAudioPointer,
  getQuaAudioWasmSync,
  initQuaAudioWasm,
  inspectQuaAudio,
  isQuaAudio,
  isQuaAudioBank,
  isQuaAudioPayload,
  isQuaAudioPointer,
  parseQuaAudioPointer,
  QAA_MAGIC,
  QAA_MIME_TYPE,
  QAAB_MAGIC,
  QAAB_MIME_TYPE,
  QAAR_MAGIC,
  QAAR_MIME_TYPE,
}
export type {
  QuaAudioHeaderInfo,
  QuaAudioMode,
  QuaAudioPointerInfo,
  QuaAudioSamplePrecision,
}

export interface DecodedQuaAudio {
  sampleRate: number
  channels: number
  totalSamples: number
  durationSeconds: number
  mode: QuaAudioMode
  precision: QuaAudioSamplePrecision
  /** Interleaved normalized Float32 PCM (`length === totalSamples * channels`). */
  interleavedF32: Float32Array
  /** Planar per-channel Float32 PCM suitable for WebAudio `AudioBuffer.copyToChannel`. */
  channelData: Float32Array[]
  /** Exact integer samples when decoded from `'lossless'` mode. */
  exactPcmI32?: Int32Array
}

export type { QuaAudioEncodeOptions }

export interface SolidBankTrackWavInput {
  key: string
  wavBytes: Uint8Array
  mode?: QuaAudioMode
  targetRatio?: number
}

const utf8Encoder = new TextEncoder()
const utf8Decoder = new TextDecoder()
const mountedBankHandles = new WeakMap<Uint8Array, { wasm: QuaAudioWasmExports, id: number }>()

function readLastError(wasm: QuaAudioWasmExports): string {
  const ptr = wasm.qaa_last_error_ptr()
  const len = wasm.qaa_last_error_len()
  if (!len) {
    return 'unknown QuaAudio error'
  }
  const slice = new Uint8Array(wasm.memory.buffer, ptr, len)
  return utf8Decoder.decode(slice)
}

function copyBytesToWasm(wasm: QuaAudioWasmExports, bytes: Uint8Array): number {
  const ptr = wasm.qaa_alloc(Math.max(1, bytes.byteLength))
  new Uint8Array(wasm.memory.buffer, ptr, bytes.byteLength).set(bytes)
  return ptr
}

function readLastBytes(wasm: QuaAudioWasmExports): Uint8Array {
  const ptr = wasm.qaa_last_bytes_ptr()
  const len = wasm.qaa_last_bytes_len()
  const out = new Uint8Array(len)
  out.set(new Uint8Array(wasm.memory.buffer, ptr, len))
  return out
}

function readLastDecodedAudio(wasm: QuaAudioWasmExports): DecodedQuaAudio {
  const sampleRate = wasm.qaa_last_sample_rate() >>> 0
  const channels = wasm.qaa_last_channels() >>> 0
  const lo = wasm.qaa_last_total_samples_lo() >>> 0
  const hi = wasm.qaa_last_total_samples_hi() >>> 0
  const totalSamples = hi * 4294967296 + lo
  const modeCode = wasm.qaa_last_mode() >>> 0
  const precision = codeToPrecision(wasm.qaa_last_precision() >>> 0)

  const f32Ptr = wasm.qaa_last_f32_ptr()
  const f32Len = wasm.qaa_last_f32_len()
  const interleavedF32 = new Float32Array(f32Len)
  interleavedF32.set(new Float32Array(wasm.memory.buffer, f32Ptr, f32Len))

  const channelData: Float32Array[] = Array.from({ length: channels }, () => new Float32Array(totalSamples))
  if (channels === 1) {
    channelData[0]!.set(interleavedF32.subarray(0, totalSamples))
  }
  else if (channels === 2) {
    const left = channelData[0]!
    const right = channelData[1]!
    let i = 0
    for (; i + 3 < totalSamples; i += 4) {
      const b = i << 1
      left[i] = interleavedF32[b]!
      right[i] = interleavedF32[b + 1]!
      left[i + 1] = interleavedF32[b + 2]!
      right[i + 1] = interleavedF32[b + 3]!
      left[i + 2] = interleavedF32[b + 4]!
      right[i + 2] = interleavedF32[b + 5]!
      left[i + 3] = interleavedF32[b + 6]!
      right[i + 3] = interleavedF32[b + 7]!
    }
    for (; i < totalSamples; i++) {
      const b = i << 1
      left[i] = interleavedF32[b]!
      right[i] = interleavedF32[b + 1]!
    }
  }
  else {
    for (let i = 0; i < totalSamples; i++) {
      const base = i * channels
      for (let c = 0; c < channels; c++) {
        channelData[c]![i] = interleavedF32[base + c]!
      }
    }
  }

  let exactPcmI32: Int32Array | undefined
  if (wasm.qaa_last_has_exact_i32() !== 0) {
    const i32Ptr = wasm.qaa_last_i32_ptr()
    const i32Len = wasm.qaa_last_i32_len()
    exactPcmI32 = new Int32Array(i32Len)
    exactPcmI32.set(new Int32Array(wasm.memory.buffer, i32Ptr, i32Len))
  }

  return {
    sampleRate,
    channels,
    totalSamples,
    durationSeconds: sampleRate > 0 ? totalSamples / sampleRate : 0,
    mode: modeCode === 0 ? 'lossless' : 'lossy',
    precision,
    interleavedF32,
    channelData,
    exactPcmI32,
  }
}

function mountBankInWasm(wasm: QuaAudioWasmExports, bankBytes: Uint8Array): number {
  const bankPtr = copyBytesToWasm(wasm, bankBytes)
  try {
    const id = wasm.qaa_mount_bank(bankPtr, bankBytes.byteLength)
    if (id <= 0) {
      throw new Error(readLastError(wasm))
    }
    mountedBankHandles.set(bankBytes, { wasm, id })
    return id
  }
  finally {
    wasm.qaa_dealloc(bankPtr, Math.max(1, bankBytes.byteLength))
  }
}

/**
 * Encode a WAV byte buffer into `.qaa` (defaults to spectral lossless + solid clusters).
 */
export async function encodeWavToQuaAudio(
  wavBytes: Uint8Array,
  options: QuaAudioEncodeOptions = {},
): Promise<Uint8Array> {
  const wasm = await initQuaAudioWasm()
  const mode = options.mode === 'lossy' ? 1 : 0
  const ratio = options.targetRatio ?? 8.0
  const solid = options.solid === false ? 0 : 1

  const ptr = copyBytesToWasm(wasm, wavBytes)
  try {
    const rc = wasm.qaa_encode_wav_bytes(ptr, wavBytes.byteLength, mode, ratio, solid)
    if (rc !== 0) {
      throw new Error(readLastError(wasm))
    }
    return readLastBytes(wasm)
  }
  finally {
    wasm.qaa_dealloc(ptr, Math.max(1, wavBytes.byteLength))
  }
}

/**
 * Encode raw interleaved PCM (`Int32Array` for lossless or `Float32Array` in `[-1, 1]` for lossy/lossless) into `.qaa`.
 */
export async function encodePcmToQuaAudio(
  pcm: Float32Array | Int32Array | Int16Array,
  options: QuaAudioEncodeOptions & { sampleRate: number, channels: number },
): Promise<Uint8Array> {
  const wasm = await initQuaAudioWasm()
  const mode = options.mode ?? 'lossless'
  const solid = options.solid === false ? 0 : 1
  const channels = options.channels
  const sampleRate = options.sampleRate

  if (mode === 'lossless') {
    const precision: QuaAudioSamplePrecision = options.precision
      ?? (pcm instanceof Int16Array ? 'int16' : 'int24')
    let ints: Int32Array
    if (pcm instanceof Int32Array) {
      ints = pcm
    }
    else if (pcm instanceof Int16Array) {
      ints = Int32Array.from(pcm)
    }
    else {
      const scale = precision === 'int16' ? 32767 : 8388607
      ints = new Int32Array(pcm.length)
      for (let i = 0; i < pcm.length; i++) {
        ints[i] = Math.round(Math.max(-1, Math.min(1, pcm[i]!)) * scale)
      }
    }
    const byteLen = Math.max(4, ints.byteLength)
    const ptr = wasm.qaa_alloc(byteLen)
    try {
      new Int32Array(wasm.memory.buffer, ptr, ints.length).set(ints)
      const rc = wasm.qaa_encode_lossless_pcm_i32(
        ptr,
        ints.length,
        channels,
        sampleRate,
        precisionToCode(precision),
        solid,
      )
      if (rc !== 0) {
        throw new Error(readLastError(wasm))
      }
      return readLastBytes(wasm)
    }
    finally {
      wasm.qaa_dealloc(ptr, byteLen)
    }
  }

  let floats: Float32Array
  if (pcm instanceof Float32Array) {
    floats = pcm
  }
  else if (pcm instanceof Int16Array) {
    floats = new Float32Array(pcm.length)
    for (let i = 0; i < pcm.length; i++) {
      floats[i] = pcm[i]! / 32768
    }
  }
  else {
    const scale = options.precision === 'int16' ? 32768 : 8388608
    floats = new Float32Array(pcm.length)
    for (let i = 0; i < pcm.length; i++) {
      floats[i] = Math.max(-1, Math.min(1, pcm[i]! / scale))
    }
  }

  const byteLen = Math.max(4, floats.byteLength)
  const ptr = wasm.qaa_alloc(byteLen)
  try {
    new Float32Array(wasm.memory.buffer, ptr, floats.length).set(floats)
    const rc = wasm.qaa_encode_lossy_pcm_f32(
      ptr,
      floats.length,
      channels,
      sampleRate,
      precisionToCode(options.precision ?? 'int16'),
      options.targetRatio ?? 8.0,
      solid,
    )
    if (rc !== 0) {
      throw new Error(readLastError(wasm))
    }
    return readLastBytes(wasm)
  }
  finally {
    wasm.qaa_dealloc(ptr, byteLen)
  }
}

/**
 * Decode a `.qaa` byte buffer into planar and interleaved `Float32Array` PCM (plus exact `Int32Array` for lossless).
 */
export async function decodeQuaAudio(qaaBytes: Uint8Array): Promise<DecodedQuaAudio> {
  const wasm = await initQuaAudioWasm()
  const ptr = copyBytesToWasm(wasm, qaaBytes)
  try {
    const rc = wasm.qaa_decode_bytes(ptr, qaaBytes.byteLength)
    if (rc !== 0) {
      throw new Error(readLastError(wasm))
    }
    return readLastDecodedAudio(wasm)
  }
  finally {
    wasm.qaa_dealloc(ptr, Math.max(1, qaaBytes.byteLength))
  }
}

/**
 * Decode a named track from a `.qaab` Multi-Track Solid Audio Bank.
 * Mounts each unique `bankBytes` instance once into WASM's bounded LRU bank cache so
 * subsequent track decodes avoid re-copying bank bytes, CRC-32 validation, and directory decompression.
 */
export async function decodeSolidBankTrack(
  bankBytes: Uint8Array,
  trackKey: string,
): Promise<DecodedQuaAudio> {
  const wasm = await initQuaAudioWasm()
  const keyBytes = utf8Encoder.encode(trackKey)
  const keyPtr = copyBytesToWasm(wasm, keyBytes)
  try {
    let cached = mountedBankHandles.get(bankBytes)
    let bankId = cached && cached.wasm === wasm ? cached.id : mountBankInWasm(wasm, bankBytes)
    let rc = wasm.qaa_decode_mounted_bank_track(bankId, keyPtr, keyBytes.byteLength)
    if (rc === -2) {
      // Bank handle was evicted from WASM's bounded 4-slot LRU; re-mount transparently.
      bankId = mountBankInWasm(wasm, bankBytes)
      cached = mountedBankHandles.get(bankBytes)
      void cached
      rc = wasm.qaa_decode_mounted_bank_track(bankId, keyPtr, keyBytes.byteLength)
    }
    if (rc !== 0) {
      throw new Error(readLastError(wasm))
    }
    return readLastDecodedAudio(wasm)
  }
  finally {
    wasm.qaa_dealloc(keyPtr, Math.max(1, keyBytes.byteLength))
  }
}

/**
 * Release a `.qaab` bank from the WASM LRU cache when an asset bundle unmounts or invalidates.
 */
export async function unmountSolidBank(bankBytes: Uint8Array): Promise<void> {
  const cached = mountedBankHandles.get(bankBytes)
  if (!cached) {
    return
  }
  mountedBankHandles.delete(bankBytes)
  cached.wasm.qaa_unmount_bank(cached.id)
}

/**
 * Build a `.qaab` Multi-Track Solid Audio Bank from WAV buffers via the cleanroom WASM engine.
 */
export async function buildSolidBankFromWavs(
  tracks: readonly SolidBankTrackWavInput[],
  solidChunkBudgetBytes = 512 * 1024,
): Promise<Uint8Array> {
  const wasm = await initQuaAudioWasm()
  const keyBuffers = tracks.map(t => utf8Encoder.encode(t.key))
  let totalLen = 4
  for (let i = 0; i < tracks.length; i++) {
    totalLen += 12 + keyBuffers[i]!.byteLength + tracks[i]!.wavBytes.byteLength
  }

  const packed = new Uint8Array(totalLen)
  const view = new DataView(packed.buffer)
  view.setUint32(0, tracks.length, true)
  let offset = 4
  for (let i = 0; i < tracks.length; i++) {
    const t = tracks[i]!
    const kb = keyBuffers[i]!
    const modeCode = t.mode === 'lossy'
      ? Math.max(120, Math.round((t.targetRatio ?? 8.0) * 100))
      : 0
    view.setUint32(offset, kb.byteLength, true)
    offset += 4
    packed.set(kb, offset)
    offset += kb.byteLength
    view.setUint32(offset, modeCode, true)
    offset += 4
    view.setUint32(offset, t.wavBytes.byteLength, true)
    offset += 4
    packed.set(t.wavBytes, offset)
    offset += t.wavBytes.byteLength
  }

  const ptr = copyBytesToWasm(wasm, packed)
  try {
    const rc = wasm.qaa_build_solid_bank_from_wavs(ptr, packed.byteLength, solidChunkBudgetBytes)
    if (rc !== 0) {
      throw new Error(readLastError(wasm))
    }
    return readLastBytes(wasm)
  }
  finally {
    wasm.qaa_dealloc(ptr, Math.max(1, packed.byteLength))
  }
}

/**
 * Serialize decoded QuaAudio back to a standard RIFF/WAVE byte buffer (16/24-bit int or 32-bit float).
 */
export function encodeDecodedToWav(decoded: DecodedQuaAudio): Uint8Array {
  const { sampleRate, channels, totalSamples, precision, exactPcmI32, interleavedF32 } = decoded
  const bitsPerSample = precision === 'int8' ? 8 : precision === 'int24' ? 24 : precision === 'float32' ? 32 : 16
  const fmtTag = precision === 'float32' && !exactPcmI32 ? 3 : 1
  const outBits = fmtTag === 3 ? 32 : bitsPerSample === 32 ? 24 : bitsPerSample
  const bytesPerSample = outBits / 8
  const sampleValues = totalSamples * channels
  const dataLen = sampleValues * bytesPerSample
  const out = new Uint8Array(44 + dataLen)
  const view = new DataView(out.buffer)

  // RIFF header
  out.set([0x52, 0x49, 0x46, 0x46], 0) // RIFF
  view.setUint32(4, 36 + dataLen, true)
  out.set([0x57, 0x41, 0x56, 0x45], 8) // WAVE
  out.set([0x66, 0x6D, 0x74, 0x20], 12) // fmt 
  view.setUint32(16, 16, true)
  view.setUint16(20, fmtTag, true)
  view.setUint16(22, channels, true)
  view.setUint32(24, sampleRate, true)
  view.setUint32(28, sampleRate * channels * bytesPerSample, true)
  view.setUint16(32, channels * bytesPerSample, true)
  view.setUint16(34, outBits, true)
  out.set([0x64, 0x61, 0x74, 0x61], 36) // data
  view.setUint32(40, dataLen, true)

  let p = 44
  if (fmtTag === 3) {
    for (let i = 0; i < sampleValues; i++) {
      view.setFloat32(p, interleavedF32[i]!, true)
      p += 4
    }
  }
  else if (outBits === 16) {
    for (let i = 0; i < sampleValues; i++) {
      const s = exactPcmI32
        ? Math.max(-32768, Math.min(32767, exactPcmI32[i]!))
        : Math.round(Math.max(-1, Math.min(1, interleavedF32[i]!)) * 32767)
      view.setInt16(p, s, true)
      p += 2
    }
  }
  else if (outBits === 24) {
    for (let i = 0; i < sampleValues; i++) {
      const s = exactPcmI32
        ? Math.max(-8388608, Math.min(8388607, exactPcmI32[i]!))
        : Math.round(Math.max(-1, Math.min(1, interleavedF32[i]!)) * 8388607)
      out[p] = s & 0xFF
      out[p + 1] = (s >> 8) & 0xFF
      out[p + 2] = (s >> 16) & 0xFF
      p += 3
    }
  }
  else {
    for (let i = 0; i < sampleValues; i++) {
      const s = exactPcmI32
        ? Math.max(-128, Math.min(127, exactPcmI32[i]!))
        : Math.round(Math.max(-1, Math.min(1, interleavedF32[i]!)) * 127)
      out[p] = (s + 128) & 0xFF
      p += 1
    }
  }

  return out
}
