import type {
  QuaAudioCompressionLevel,
  QuaAudioEncodeOptions,
  QuaAudioHeaderInfo,
  QuaAudioMode,
  QuaAudioPointerInfo,
  QuaAudioSamplePrecision,
} from './header.js'
import type { DecodedQuaAudio, PlanarFloatDecodeView, QuaAudioStreamHandle } from './decoder-core.js'
import { copyBytesToWasm, decodeBytes, decodePlanar, decodePlanarTrack, decodeTrack, openStream, readLastError } from './decoder-core.js'
import type { QuaAudioWasmExports } from './wasm-loader.js'
import {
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
  QuaAudioCompressionLevel,
  QuaAudioHeaderInfo,
  QuaAudioMode,
  QuaAudioPointerInfo,
  QuaAudioSamplePrecision,
}

export type { DecodedQuaAudio } from './decoder-core.js'
export { encodeDecodedToWav, unmountSolidBank } from './decoder-core.js'
export type { QuaAudioEncodeOptions }

export interface SolidBankTrackWavInput {
  key: string
  wavBytes: Uint8Array
  mode?: QuaAudioMode
  targetRatio?: number
  quality?: number
  targetSampleRate?: number
  targetChannels?: number
}

export interface QuaAudioResampleOptions {
  /** Input sample rate in Hz (`1..768000`). */
  sampleRate: number
  /** Target output sample rate in Hz (`1..768000`). Defaults to `sampleRate`. */
  targetSampleRate?: number
  /** Input channel count (`1..8`). */
  channels: number
  /** Target output channel count (`1..8`). Defaults to `channels`. */
  targetChannels?: number
  /** Sample precision when `pcm` is an `Int32Array` (defaults to `'int24'`). */
  precision?: QuaAudioSamplePrecision
}

export interface ResampledQuaAudioPcm {
  pcm: Float32Array
  sampleRate: number
  channels: number
  totalSamples: number
}

function normalizeOptionalSampleRate(rate: number | undefined, fieldName = 'targetSampleRate'): number | undefined {
  if (rate === undefined) {
    return undefined
  }
  if (!Number.isInteger(rate) || rate < 1 || rate > 768_000) {
    throw new RangeError(`QuaAudio ${fieldName} must be an integer between 1 and 768000 (received ${rate})`)
  }
  return rate
}

function normalizeOptionalChannels(channels: number | undefined, fieldName = 'targetChannels'): number | undefined {
  if (channels === undefined) {
    return undefined
  }
  if (!Number.isInteger(channels) || channels < 1 || channels > 8) {
    throw new RangeError(`QuaAudio ${fieldName} must be an integer between 1 and 8 (received ${channels})`)
  }
  return channels
}

const utf8Encoder = new TextEncoder()

function compressionCode(level: QuaAudioCompressionLevel = 'standard'): number {
  if (level === 'standard') return 0
  if (level === 'high') return 1
  throw new RangeError('Invalid QuaAudio compression level')
}

function readLastBytes(wasm: QuaAudioWasmExports): Uint8Array {
  try {
    const ptr = wasm.qaa_last_bytes_ptr()
    const len = wasm.qaa_last_bytes_len()
    const out = new Uint8Array(len)
    out.set(new Uint8Array(wasm.memory.buffer, ptr, len))
    return out
  }
  finally {
    wasm.qaa_release_last_output()
  }
}

/**
 * Resample and/or remix interleaved PCM (`Float32Array`, `Int16Array`, or `Int32Array`) using
 * QuaAudio's cleanroom Kaiser-windowed sinc resampler (`> 96 dB` stopband attenuation).
 */
export async function resamplePcm(
  pcm: Float32Array | Int32Array | Int16Array,
  options: QuaAudioResampleOptions,
): Promise<ResampledQuaAudioPcm> {
  const srcRate = normalizeOptionalSampleRate(options.sampleRate, 'sampleRate')!
  const dstRate = normalizeOptionalSampleRate(options.targetSampleRate, 'targetSampleRate') ?? srcRate
  const srcChannels = normalizeOptionalChannels(options.channels, 'channels')!
  const dstChannels = normalizeOptionalChannels(options.targetChannels, 'targetChannels') ?? srcChannels
  if (pcm.length % srcChannels !== 0) {
    throw new RangeError(`Interleaved PCM length (${pcm.length}) must be divisible by channels (${srcChannels})`)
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
  else if (options.precision === 'float32') {
    floats = new Float32Array(pcm.buffer, pcm.byteOffset, pcm.length)
  }
  else {
    const scale = options.precision === 'int8'
      ? 128
      : options.precision === 'int16'
        ? 32768
        : options.precision === 'int32' ? 2147483648 : 8388608
    floats = new Float32Array(pcm.length)
    for (let i = 0; i < pcm.length; i++) {
      floats[i] = pcm[i]! / scale
    }
  }

  if (srcRate === dstRate && srcChannels === dstChannels) {
    const copy = new Float32Array(floats.length)
    copy.set(floats)
    return {
      pcm: copy,
      sampleRate: dstRate,
      channels: dstChannels,
      totalSamples: copy.length / dstChannels,
    }
  }

  const wasm = await initQuaAudioWasm()
  const byteLen = Math.max(4, floats.byteLength)
  const ptr = wasm.qaa_alloc(byteLen)
  try {
    new Float32Array(wasm.memory.buffer, ptr, floats.length).set(floats)
    const rc = wasm.qaa_resample_pcm_f32(
      ptr,
      floats.length,
      srcChannels,
      dstChannels,
      srcRate,
      dstRate,
    )
    if (rc !== 0) {
      throw new Error(readLastError(wasm))
    }
    const outPtr = wasm.qaa_last_f32_ptr()
    const outLen = wasm.qaa_last_f32_len()
    const out = new Float32Array(outLen)
    out.set(new Float32Array(wasm.memory.buffer, outPtr, outLen))
    return {
      pcm: out,
      sampleRate: dstRate,
      channels: dstChannels,
      totalSamples: outLen / dstChannels,
    }
  }
  finally {
    wasm.qaa_release_last_output()
    wasm.qaa_dealloc(ptr, byteLen)
  }
}

/**
 * Resample and/or remix a RIFF/WAVE PCM buffer (8/16/24/32-bit int or 32-bit float) via
 * QuaAudio's cleanroom Kaiser-windowed sinc resampler, preserving the WAV's sample precision.
 */
export async function resampleWavBytes(
  wavBytes: Uint8Array,
  options: { sampleRate?: number, channels?: number } = {},
): Promise<Uint8Array> {
  const dstRate = normalizeOptionalSampleRate(options.sampleRate, 'sampleRate') ?? 0
  const dstChannels = normalizeOptionalChannels(options.channels, 'channels') ?? 0
  if (dstRate === 0 && dstChannels === 0) {
    return wavBytes
  }
  const wasm = await initQuaAudioWasm()
  const ptr = copyBytesToWasm(wasm, wavBytes)
  try {
    const rc = wasm.qaa_resample_wav_bytes(ptr, wavBytes.byteLength, dstRate, dstChannels)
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
 * Encode a WAV byte buffer into `.qaa` (defaults to lossless + solid clusters). Lossless mode keeps
 * the WAV's own format (8/16/24/32-bit integer or 32-bit float) bit-exactly unless resampling or
 * channel remixing is requested via `targetSampleRate` / `targetChannels`.
 */
export async function encodeWavToQuaAudio(
  wavBytes: Uint8Array,
  options: QuaAudioEncodeOptions = {},
): Promise<Uint8Array> {
  const wasm = await initQuaAudioWasm()
  const hasQuality = options.mode === 'lossy' && options.quality !== undefined
  if (hasQuality && (options.quality! < 0 || options.quality! > 1 || Number.isNaN(options.quality!))) {
    throw new RangeError('QuaAudio lossy quality must be between 0 and 1')
  }
  const dstRate = normalizeOptionalSampleRate(options.targetSampleRate, 'targetSampleRate') ?? 0
  const dstChannels = normalizeOptionalChannels(options.targetChannels, 'targetChannels') ?? 0
  const mode = options.mode === 'lossy' ? (hasQuality ? 2 : 1) : 0
  const param = hasQuality ? options.quality! : (options.targetRatio ?? 8.0)
  const solid = options.solid === false ? 0 : 1

  const ptr = copyBytesToWasm(wasm, wavBytes)
  try {
    const rc = (dstRate !== 0 || dstChannels !== 0)
      ? wasm.qaa_encode_wav_bytes_resampled(
          ptr,
          wavBytes.byteLength,
          mode,
          param,
          solid,
          compressionCode(options.compressionLevel),
          dstRate,
          dstChannels,
        )
      : wasm.qaa_encode_wav_bytes_with_level(
          ptr, wavBytes.byteLength, mode, param, solid, compressionCode(options.compressionLevel),
        )
    if (rc !== 0) {
      throw new Error(readLastError(wasm))
    }
    return readLastBytes(wasm)
  }
  finally {
    wasm.qaa_dealloc(ptr, Math.max(1, wavBytes.byteLength))
  }
}

const INT_PRECISION_SCALE: Record<Exclude<QuaAudioSamplePrecision, 'float32'>, number> = {
  int8: 127,
  int16: 32767,
  int24: 8388607,
  int32: 2147483647,
}

const INT_PRECISION_TWO_COMP_SCALE: Record<Exclude<QuaAudioSamplePrecision, 'float32'>, number> = {
  int8: 128,
  int16: 32768,
  int24: 8388608,
  int32: 2147483648,
}

/**
 * Encode raw interleaved PCM into `.qaa`: integer samples (`Int16Array`, or `Int32Array` holding
 * values of the chosen bit depth) or `Float32Array`. Lossless `Float32Array` input is stored
 * bit-exactly unless an integer `precision` or resampling (`targetSampleRate` / `targetChannels`)
 * is requested.
 */
export async function encodePcmToQuaAudio(
  pcm: Float32Array | Int32Array | Int16Array,
  options: QuaAudioEncodeOptions & { sampleRate: number, channels: number },
): Promise<Uint8Array> {
  const srcChannels = normalizeOptionalChannels(options.channels, 'channels')!
  const srcRate = normalizeOptionalSampleRate(options.sampleRate, 'sampleRate')!
  const dstRate = normalizeOptionalSampleRate(options.targetSampleRate, 'targetSampleRate') ?? srcRate
  const dstChannels = normalizeOptionalChannels(options.targetChannels, 'targetChannels') ?? srcChannels
  const inferredPrecision: QuaAudioSamplePrecision = options.precision
    ?? (pcm instanceof Int16Array ? 'int16' : pcm instanceof Float32Array ? 'float32' : 'int24')

  let activePcm: Float32Array | Int32Array | Int16Array = pcm
  let channels = srcChannels
  let sampleRate = srcRate
  let wasResampled = false

  if (dstRate !== srcRate || dstChannels !== srcChannels) {
    const resampled = await resamplePcm(pcm, {
      sampleRate: srcRate,
      targetSampleRate: dstRate,
      channels: srcChannels,
      targetChannels: dstChannels,
      precision: inferredPrecision,
    })
    activePcm = resampled.pcm
    channels = resampled.channels
    sampleRate = resampled.sampleRate
    wasResampled = true
  }

  const wasm = await initQuaAudioWasm()
  const mode = options.mode ?? 'lossless'
  const solid = options.solid === false ? 0 : 1

  if (mode === 'lossless') {
    const precision: QuaAudioSamplePrecision = inferredPrecision
    let ints: Int32Array
    if (activePcm instanceof Int32Array) {
      ints = activePcm
    }
    else if (activePcm instanceof Int16Array) {
      ints = Int32Array.from(activePcm)
    }
    else if (precision === 'float32') {
      // Exact IEEE-754 bit patterns; the codec restores them bit for bit.
      ints = new Int32Array(activePcm.buffer, activePcm.byteOffset, activePcm.length)
    }
    else if (wasResampled) {
      const scale = INT_PRECISION_TWO_COMP_SCALE[precision]
      ints = new Int32Array(activePcm.length)
      for (let i = 0; i < activePcm.length; i++) {
        const v = activePcm[i]!
        ints[i] = Number.isFinite(v)
          ? Math.max(-scale, Math.min(scale - 1, Math.round(v * scale)))
          : 0
      }
    }
    else {
      const scale = INT_PRECISION_SCALE[precision]
      ints = new Int32Array(activePcm.length)
      for (let i = 0; i < activePcm.length; i++) {
        ints[i] = Math.round(Math.max(-1, Math.min(1, activePcm[i]!)) * scale)
      }
    }
    const byteLen = Math.max(4, ints.byteLength)
    const ptr = wasm.qaa_alloc(byteLen)
    try {
      new Int32Array(wasm.memory.buffer, ptr, ints.length).set(ints)
      const rc = wasm.qaa_encode_lossless_pcm_i32_with_level(
        ptr,
        ints.length,
        channels,
        sampleRate,
        precisionToCode(precision),
        solid,
        compressionCode(options.compressionLevel),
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
  if (activePcm instanceof Float32Array) {
    if (wasResampled) {
      floats = new Float32Array(activePcm.length)
      for (let i = 0; i < activePcm.length; i++) {
        floats[i] = Math.max(-1, Math.min(1, activePcm[i]!))
      }
    }
    else {
      floats = activePcm
    }
  }
  else if (activePcm instanceof Int16Array) {
    floats = new Float32Array(activePcm.length)
    for (let i = 0; i < activePcm.length; i++) {
      floats[i] = activePcm[i]! / 32768
    }
  }
  else {
    const scale = options.precision === 'int8'
      ? 128
      : options.precision === 'int16'
        ? 32768
        : options.precision === 'int32' ? 2147483648 : 8388608
    floats = new Float32Array(activePcm.length)
    for (let i = 0; i < activePcm.length; i++) {
      floats[i] = Math.max(-1, Math.min(1, activePcm[i]! / scale))
    }
  }

  if (options.quality !== undefined && (options.quality < 0 || options.quality > 1 || Number.isNaN(options.quality))) {
    throw new RangeError('QuaAudio lossy quality must be between 0 and 1')
  }

  const byteLen = Math.max(4, floats.byteLength)
  const ptr = wasm.qaa_alloc(byteLen)
  try {
    new Float32Array(wasm.memory.buffer, ptr, floats.length).set(floats)
    const rc = options.quality !== undefined
      ? wasm.qaa_encode_lossy_quality_pcm_f32_with_level(
          ptr,
          floats.length,
          channels,
          sampleRate,
          precisionToCode(options.precision ?? 'int16'),
          options.quality,
          solid,
          compressionCode(options.compressionLevel),
        )
      : wasm.qaa_encode_lossy_pcm_f32_with_level(
          ptr,
          floats.length,
          channels,
          sampleRate,
          precisionToCode(options.precision ?? 'int16'),
          options.targetRatio ?? 8.0,
          solid,
          compressionCode(options.compressionLevel),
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

/** Decode a standalone QAA stream. */
export async function decodeQuaAudio(qaaBytes: Uint8Array): Promise<DecodedQuaAudio> {
  return decodeBytes(await initQuaAudioWasm(), qaaBytes)
}

/** Mount the bank once and decode a track by its logical key. */
export async function decodeSolidBankTrack(
  bankBytes: Uint8Array,
  trackKey: string,
): Promise<DecodedQuaAudio> {
  return decodeTrack(await initQuaAudioWasm(), bankBytes, trackKey)
}

export type { PlanarFloatDecodeView, QuaAudioStreamHandle } from './decoder-core.js'

/** Channel views borrow WASM memory only for the synchronous duration of consume. */
export async function decodeQuaAudioPlanarToConsumer<T>(
  qaaBytes: Uint8Array,
  consume: (view: PlanarFloatDecodeView) => T,
): Promise<T> {
  return decodePlanar(await initQuaAudioWasm(), qaaBytes, consume)
}

export async function decodeSolidBankTrackPlanarToConsumer<T>(
  bankBytes: Uint8Array,
  trackKey: string,
  consume: (view: PlanarFloatDecodeView) => T,
): Promise<T> {
  return decodePlanarTrack(await initQuaAudioWasm(), bankBytes, trackKey, consume)
}

export async function openQuaAudioStream(qaaBytes: Uint8Array): Promise<QuaAudioStreamHandle> {
  return openStream(await initQuaAudioWasm(), qaaBytes)
}

/**
 * Build a `.qaab` Multi-Track Solid Audio Bank from WAV buffers via the cleanroom WASM engine.
 */
export async function buildSolidBankFromWavs(
  tracks: readonly SolidBankTrackWavInput[],
  solidChunkBudgetBytes = 512 * 1024,
  compressionLevel: QuaAudioCompressionLevel = 'standard',
): Promise<Uint8Array> {
  const wasm = await initQuaAudioWasm()
  const preparedWavBytes: Uint8Array[] = new Array(tracks.length)
  for (let i = 0; i < tracks.length; i++) {
    const t = tracks[i]!
    preparedWavBytes[i] = (t.targetSampleRate !== undefined || t.targetChannels !== undefined)
      ? await resampleWavBytes(t.wavBytes, { sampleRate: t.targetSampleRate, channels: t.targetChannels })
      : t.wavBytes
  }
  const keyBuffers = tracks.map(t => utf8Encoder.encode(t.key))
  let totalLen = 4
  for (let i = 0; i < tracks.length; i++) {
    totalLen += 12 + keyBuffers[i]!.byteLength + preparedWavBytes[i]!.byteLength
  }

  const packed = new Uint8Array(totalLen)
  const view = new DataView(packed.buffer)
  view.setUint32(0, tracks.length, true)
  let offset = 4
  for (let i = 0; i < tracks.length; i++) {
    const t = tracks[i]!
    const wavBytes = preparedWavBytes[i]!
    const kb = keyBuffers[i]!
    let modeCode = 0
    if (t.mode === 'lossy') {
      if (t.quality !== undefined) {
        if (t.quality < 0 || t.quality > 1 || Number.isNaN(t.quality)) {
          throw new RangeError('QuaAudio lossy quality must be between 0 and 1')
        }
        modeCode = (0x80000000 | Math.round(t.quality * 1000)) >>> 0
      }
      else {
        modeCode = Math.max(120, Math.round((t.targetRatio ?? 8.0) * 100))
      }
    }
    view.setUint32(offset, kb.byteLength, true)
    offset += 4
    packed.set(kb, offset)
    offset += kb.byteLength
    view.setUint32(offset, modeCode, true)
    offset += 4
    view.setUint32(offset, wavBytes.byteLength, true)
    offset += 4
    packed.set(wavBytes, offset)
    offset += wavBytes.byteLength
  }

  const ptr = copyBytesToWasm(wasm, packed)
  try {
    const rc = wasm.qaa_build_solid_bank_from_wavs_with_level(
      ptr, packed.byteLength, solidChunkBudgetBytes, compressionCode(compressionLevel),
    )
    if (rc !== 0) {
      throw new Error(readLastError(wasm))
    }
    return readLastBytes(wasm)
  }
  finally {
    wasm.qaa_dealloc(ptr, Math.max(1, packed.byteLength))
  }
}
