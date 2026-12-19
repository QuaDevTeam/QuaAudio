import type { QuaAudioMode, QuaAudioSamplePrecision } from './header.js'
import type { QuaAudioDecoderExports } from './wasm-shared.js'
import { codeToPrecision } from './header.js'

export interface DecodedQuaAudio {
  sampleRate: number
  channels: number
  totalSamples: number
  durationSeconds: number
  mode: QuaAudioMode
  precision: QuaAudioSamplePrecision
  /**
   * Interleaved Float32 PCM (`length === totalSamples * channels`), normalized to `[-1, 1)`
   * for integer precisions and holding the exact stored values for lossless `'float32'`.
   */
  interleavedF32: Float32Array
  /** Planar per-channel Float32 PCM suitable for WebAudio `AudioBuffer.copyToChannel`. */
  channelData: Float32Array[]
  /**
   * Exact samples when decoded from `'lossless'` mode: integers of the stored bit depth, or the
   * IEEE-754 bit patterns for `'float32'` (bit-exact even for NaN payloads).
   */
  exactPcmI32?: Int32Array
}

const utf8Encoder = new TextEncoder()
const utf8Decoder = new TextDecoder()
const mountedBankHandles = new WeakMap<Uint8Array, { wasm: QuaAudioDecoderExports, id: number }>()

export function readLastError(wasm: QuaAudioDecoderExports): string {
  const ptr = wasm.qaa_last_error_ptr()
  const len = wasm.qaa_last_error_len()
  if (!len) {
    return 'unknown QuaAudio error'
  }
  const slice = new Uint8Array(wasm.memory.buffer, ptr, len)
  return utf8Decoder.decode(slice)
}

export function copyBytesToWasm(wasm: QuaAudioDecoderExports, bytes: Uint8Array): number {
  const ptr = wasm.qaa_alloc(Math.max(1, bytes.byteLength))
  new Uint8Array(wasm.memory.buffer, ptr, bytes.byteLength).set(bytes)
  return ptr
}

function readLastDecodedAudio(wasm: QuaAudioDecoderExports): DecodedQuaAudio {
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

function mountBankInWasm(wasm: QuaAudioDecoderExports, bankBytes: Uint8Array): number {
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
 * Decode a `.qaa` byte buffer into planar and interleaved `Float32Array` PCM (plus exact `Int32Array` for lossless).
 */
export function decodeBytes(wasm: QuaAudioDecoderExports, qaaBytes: Uint8Array): DecodedQuaAudio {
  const ptr = copyBytesToWasm(wasm, qaaBytes)
  try {
    const rc = wasm.qaa_decode_bytes(ptr, qaaBytes.byteLength)
    if (rc !== 0) {
      throw new Error(readLastError(wasm))
    }
    return readLastDecodedAudio(wasm)
  }
  finally {
    wasm.qaa_release_last_output()
    wasm.qaa_dealloc(ptr, Math.max(1, qaaBytes.byteLength))
  }
}

/**
 * Decode a named track from a `.qaab` Multi-Track Solid Audio Bank.
 * Mounts each unique `bankBytes` instance once into WASM's bounded LRU bank cache so
 * subsequent track decodes avoid re-copying bank bytes, CRC-32 validation, and directory decompression.
 */
export function decodeTrack(
  decoder: QuaAudioDecoderExports,
  bankBytes: Uint8Array,
  trackKey: string,
): DecodedQuaAudio {
  // Full codec and playback entry points share mounted handles. A handle
  // must always be used with the instance that owns it.
  const cached = mountedBankHandles.get(bankBytes)
  const wasm = cached?.wasm ?? decoder
  const keyBytes = utf8Encoder.encode(trackKey)
  const keyPtr = copyBytesToWasm(wasm, keyBytes)
  try {
    let bankId = cached?.id ?? mountBankInWasm(wasm, bankBytes)
    let rc = wasm.qaa_decode_mounted_bank_track(bankId, keyPtr, keyBytes.byteLength)
    if (rc === -2) {
      // Bank handle was evicted from WASM's bounded 4-slot LRU; re-mount transparently.
      bankId = mountBankInWasm(wasm, bankBytes)
      rc = wasm.qaa_decode_mounted_bank_track(bankId, keyPtr, keyBytes.byteLength)
    }
    if (rc !== 0) {
      throw new Error(readLastError(wasm))
    }
    return readLastDecodedAudio(wasm)
  }
  finally {
    wasm.qaa_release_last_output()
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
 * Serialize decoded QuaAudio back to a standard RIFF/WAVE byte buffer (8/16/24/32-bit int or
 * 32-bit float). Lossless audio is written in its original sample format bit-exactly; lossy
 * `'int32'` audio is written as 24-bit PCM.
 */
export function encodeDecodedToWav(decoded: DecodedQuaAudio): Uint8Array {
  const { sampleRate, channels, totalSamples, precision, exactPcmI32, interleavedF32 } = decoded
  const fmtTag = precision === 'float32' ? 3 : 1
  const outBits = precision === 'int8'
    ? 8
    : precision === 'int16'
      ? 16
      : precision === 'int24' || (precision === 'int32' && !exactPcmI32) ? 24 : 32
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
  if (outBits === 32 && exactPcmI32) {
    // Exact 32-bit integers or IEEE-754 bit patterns.
    for (let i = 0; i < sampleValues; i++) {
      view.setInt32(p, exactPcmI32[i]!, true)
      p += 4
    }
  }
  else if (fmtTag === 3) {
    for (let i = 0; i < sampleValues; i++) {
      view.setFloat32(p, interleavedF32[i]!, true)
      p += 4
    }
  }
  else if (outBits === 32) {
    for (let i = 0; i < sampleValues; i++) {
      view.setInt32(p, Math.round(Math.max(-1, Math.min(1, interleavedF32[i]!)) * 2147483647), true)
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

export interface PlanarFloatDecodeView {
  sampleRate: number
  channels: number
  totalSamples: number
  getChannelView: (channel: number) => Float32Array
}

function consumeLastPlanarF32<T>(
  wasm: QuaAudioDecoderExports,
  consume: (view: PlanarFloatDecodeView) => T,
): T {
  try {
    const sampleRate = wasm.qaa_last_sample_rate() >>> 0
    const channels = wasm.qaa_last_channels() >>> 0
    const lo = wasm.qaa_last_total_samples_lo() >>> 0
    const hi = wasm.qaa_last_total_samples_hi() >>> 0
    const totalSamples = hi * 4294967296 + lo
    const f32Ptr = wasm.qaa_last_f32_ptr()
    return consume({
      sampleRate,
      channels,
      totalSamples,
      getChannelView: (channel: number) =>
        new Float32Array(wasm.memory.buffer, f32Ptr + channel * totalSamples * 4, totalSamples),
    })
  }
  finally {
    wasm.qaa_release_last_output()
  }
}

/**
 * Decode a `.qaa` payload directly into planar `Float32Array` views over WASM memory with zero
 * intermediate JS heap allocations and immediate WASM buffer reclamation after `consume` returns.
 */
export function decodePlanar<T>(
  wasm: QuaAudioDecoderExports,
  qaaBytes: Uint8Array,
  consume: (view: PlanarFloatDecodeView) => T,
): T {
  const ptr = copyBytesToWasm(wasm, qaaBytes)
  try {
    const rc = wasm.qaa_decode_bytes_planar_f32(ptr, qaaBytes.byteLength)
    if (rc !== 0) {
      throw new Error(readLastError(wasm))
    }
    return consumeLastPlanarF32(wasm, consume)
  }
  finally {
    wasm.qaa_dealloc(ptr, Math.max(1, qaaBytes.byteLength))
  }
}

/**
 * Decode a `.qaab` solid bank track directly into planar `Float32Array` views over WASM memory
 * with zero intermediate JS heap allocations and immediate WASM buffer reclamation.
 */
export function decodePlanarTrack<T>(
  decoder: QuaAudioDecoderExports,
  bankBytes: Uint8Array,
  trackKey: string,
  consume: (view: PlanarFloatDecodeView) => T,
): T {
  const cached = mountedBankHandles.get(bankBytes)
  const wasm = cached?.wasm ?? decoder
  const keyBytes = utf8Encoder.encode(trackKey)
  const keyPtr = copyBytesToWasm(wasm, keyBytes)
  try {
    let bankId = cached?.id ?? mountBankInWasm(wasm, bankBytes)
    let rc = wasm.qaa_decode_mounted_bank_track_planar_f32(bankId, keyPtr, keyBytes.byteLength)
    if (rc === -2) {
      bankId = mountBankInWasm(wasm, bankBytes)
      rc = wasm.qaa_decode_mounted_bank_track_planar_f32(bankId, keyPtr, keyBytes.byteLength)
    }
    if (rc !== 0) {
      throw new Error(readLastError(wasm))
    }
    return consumeLastPlanarF32(wasm, consume)
  }
  finally {
    wasm.qaa_dealloc(keyPtr, Math.max(1, keyBytes.byteLength))
  }
}

export interface QuaAudioStreamHandle {
  readonly sampleRate: number
  readonly channels: number
  readonly totalSamples: number
  readonly durationSeconds: number
  readonly closed: boolean
  seekToSample: (sampleIndex: number) => void
  readPlanarFramesToConsumer: <T>(
    maxFrames: number,
    consume: (frames: number, getChannelView: (channel: number) => Float32Array) => T,
  ) => T
  close: () => void
}

/**
 * Open a memory-bounded cluster-by-cluster `.qaa` stream decoder backed by WASM `QaaStreamDecoder`.
 */
export function openStream(wasm: QuaAudioDecoderExports, qaaBytes: Uint8Array): QuaAudioStreamHandle {
  const ptr = copyBytesToWasm(wasm, qaaBytes)
  let streamId = 0
  try {
    streamId = wasm.qaa_stream_open(ptr, qaaBytes.byteLength)
    if (streamId <= 0) {
      throw new Error(readLastError(wasm))
    }
  }
  finally {
    wasm.qaa_dealloc(ptr, Math.max(1, qaaBytes.byteLength))
  }

  const sampleRate = wasm.qaa_last_sample_rate() >>> 0
  const channels = wasm.qaa_last_channels() >>> 0
  const lo = wasm.qaa_last_total_samples_lo() >>> 0
  const hi = wasm.qaa_last_total_samples_hi() >>> 0
  const totalSamples = hi * 4294967296 + lo
  const durationSeconds = sampleRate > 0 ? totalSamples / sampleRate : 0
  let isClosed = false

  return {
    sampleRate,
    channels,
    totalSamples,
    durationSeconds,
    get closed() {
      return isClosed
    },
    seekToSample(sampleIndex: number) {
      if (isClosed) {
        return
      }
      const clamped = Math.max(0, Math.min(totalSamples, Math.floor(sampleIndex)))
      const sLo = clamped >>> 0
      const sHi = Math.floor(clamped / 4294967296) >>> 0
      const rc = wasm.qaa_stream_seek(streamId, sLo, sHi)
      if (rc !== 0) {
        throw new Error(readLastError(wasm))
      }
    },
    readPlanarFramesToConsumer<T>(
      maxFrames: number,
      consume: (frames: number, getChannelView: (channel: number) => Float32Array) => T,
    ): T {
      if (isClosed || maxFrames <= 0) {
        return consume(0, () => new Float32Array(0))
      }
      const frames = wasm.qaa_stream_read_planar_f32(streamId, Math.floor(maxFrames))
      if (frames < 0) {
        throw new Error(readLastError(wasm))
      }
      try {
        const f32Ptr = wasm.qaa_last_f32_ptr()
        return consume(frames, (channel: number) =>
          new Float32Array(wasm.memory.buffer, f32Ptr + channel * frames * 4, frames))
      }
      finally {
        wasm.qaa_release_last_output()
      }
    },
    close() {
      if (isClosed) {
        return
      }
      isClosed = true
      wasm.qaa_stream_close(streamId)
    },
  }
}
