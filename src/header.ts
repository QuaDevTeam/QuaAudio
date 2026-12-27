export const QAA_MAGIC = 'QAA1'
export const QAAB_MAGIC = 'QAAB'
export const QAAR_MAGIC = 'QAAR'
export const QAA_MIME_TYPE = 'audio/x-quaaudio'
export const QAAB_MIME_TYPE = 'application/x-quaaudio-bank'
export const QAAR_MIME_TYPE = 'audio/x-quaaudio-ref'

export type QuaAudioCompressionLevel = 'standard' | 'high'
export type QuaAudioMode = 'lossless' | 'lossy'
export type QuaAudioSamplePrecision = 'int8' | 'int16' | 'int24' | 'int32' | 'float32'

export interface QuaAudioEncodeOptions {
  /**
   * Compression mode. Defaults to `'lossless'` (bit-exact adaptive linear prediction + rANS,
   * with blank elision).
   */
  mode?: QuaAudioMode
  /** Offline 'high' spends more build time on lossless prediction and lets VBR
   * exceed its target ratio without changing the decoded samples. Default 'standard'. */
  compressionLevel?: QuaAudioCompressionLevel
  /**
   * Target compression ratio relative to uncompressed PCM for `'lossy'` VBR mode (e.g. `8` = 8:1, `12` = 12:1).
   * Ignored when `quality` is specified. Defaults to `8`.
   */
  targetRatio?: number
  /**
   * Constant-perceptual-quality setting (`0` to `1`) for `'lossy'` VBR mode (e.g. `0.55` ≈ reference
   * perceptual masking threshold, `0.75` ≈ high fidelity, `0.9` ≈ transparent).
   * When set, single-pass perceptual water-filling automatically compresses sparse stems/pauses
   * at 20x–50x while allocating full bitrate to dense harmonic passages.
   */
  quality?: number
  /**
   * Enable solid cross-frame LZ77 + rANS compression inside seekable clusters. Defaults to `true`.
   */
  solid?: boolean
  /**
   * Sample precision / lossless bit depth. `Int16Array` input defaults to `'int16'`, `Int32Array`
   * to `'int24'` and lossless `Float32Array` input to `'float32'`, which keeps every float bit
   * pattern (including NaN, infinities and `-0`). Choosing an integer precision for `Float32Array`
   * input quantizes `[-1, 1]` to that bit depth first. `'int32'` stores full 32-bit integers.
   */
  precision?: QuaAudioSamplePrecision
  /**
   * Optional target output sample rate in Hz (`1..768000`). When set and different from the source
   * sample rate, resamples via QuaAudio's cleanroom Kaiser-windowed sinc resampler before encoding.
   */
  targetSampleRate?: number
  /**
   * Optional target output channel count (`1..8`). When set and different from the source channel
   * count, remixes cleanly alongside resampling before encoding.
   */
  targetChannels?: number
}

export interface QuaAudioHeaderInfo {
  format: 'QAA'
  version: number
  mode: QuaAudioMode
  targetRatio?: number
  solidClusters: boolean
  precision: QuaAudioSamplePrecision
  channels: number
  sampleRate: number
  totalSamples: number
  leadingSilentSamples: number
  trailingSilentSamples: number
  durationSeconds: number
  encodedBytes: number
}

export interface QuaAudioPointerInfo {
  bankPath: string
  trackKey: string
  sampleRate: number
  channels: number
  precision: QuaAudioSamplePrecision
  totalSamples: number
  durationSeconds: number
}

let cachedUtf8Encoder: TextEncoder | undefined
let cachedUtf8Decoder: TextDecoder | undefined

function encodeUtf8(text: string): Uint8Array {
  if (typeof globalThis.TextEncoder === 'function') {
    cachedUtf8Encoder ??= new globalThis.TextEncoder()
    return cachedUtf8Encoder.encode(text)
  }
  const bytes: number[] = []
  for (let i = 0; i < text.length; i++) {
    let code = text.charCodeAt(i)
    if (code >= 0xD800 && code <= 0xDBFF && i + 1 < text.length) {
      const next = text.charCodeAt(i + 1)
      if (next >= 0xDC00 && next <= 0xDFFF) {
        code = ((code - 0xD800) << 10) + (next - 0xDC00) + 0x10000
        i++
      }
    }
    if (code < 0x80) {
      bytes.push(code)
    }
    else if (code < 0x800) {
      bytes.push(0xC0 | (code >> 6), 0x80 | (code & 0x3F))
    }
    else if (code < 0x10000) {
      bytes.push(0xE0 | (code >> 12), 0x80 | ((code >> 6) & 0x3F), 0x80 | (code & 0x3F))
    }
    else {
      bytes.push(
        0xF0 | (code >> 18),
        0x80 | ((code >> 12) & 0x3F),
        0x80 | ((code >> 6) & 0x3F),
        0x80 | (code & 0x3F),
      )
    }
  }
  return new Uint8Array(bytes)
}

function decodeUtf8(bytes: Uint8Array): string {
  if (typeof globalThis.TextDecoder === 'function') {
    cachedUtf8Decoder ??= new globalThis.TextDecoder()
    return cachedUtf8Decoder.decode(bytes)
  }
  let out = ''
  for (let i = 0; i < bytes.length;) {
    const b0 = bytes[i++]
    if (b0 < 0x80) {
      out += String.fromCharCode(b0)
    }
    else if ((b0 & 0xE0) === 0xC0 && i < bytes.length) {
      const b1 = bytes[i++]
      out += String.fromCharCode(((b0 & 0x1F) << 6) | (b1 & 0x3F))
    }
    else if ((b0 & 0xF0) === 0xE0 && i + 1 < bytes.length) {
      const b1 = bytes[i++]
      const b2 = bytes[i++]
      out += String.fromCharCode(((b0 & 0x0F) << 12) | ((b1 & 0x3F) << 6) | (b2 & 0x3F))
    }
    else if ((b0 & 0xF8) === 0xF0 && i + 2 < bytes.length) {
      const b1 = bytes[i++]
      const b2 = bytes[i++]
      const b3 = bytes[i++]
      let cp = ((b0 & 0x07) << 18) | ((b1 & 0x3F) << 12) | ((b2 & 0x3F) << 6) | (b3 & 0x3F)
      cp -= 0x10000
      out += String.fromCharCode(0xD800 + (cp >> 10), 0xDC00 + (cp & 0x3FF))
    }
    else {
      out += '\uFFFD'
    }
  }
  return out
}

export function precisionToCode(p: QuaAudioSamplePrecision = 'int16'): number {
  switch (p) {
    case 'int8':
      return 0
    case 'int16':
      return 1
    case 'int24':
      return 2
    case 'float32':
      return 3
    case 'int32':
      return 4
  }
}

export function codeToPrecision(code: number): QuaAudioSamplePrecision {
  switch (code) {
    case 0:
      return 'int8'
    case 1:
      return 'int16'
    case 2:
      return 'int24'
    case 3:
      return 'float32'
    case 4:
      return 'int32'
    default:
      throw new Error(`Unsupported QuaAudio sample precision code: ${code}`)
  }
}

export function isQuaAudio(bytes: Uint8Array): boolean {
  return bytes.byteLength >= 4
    && bytes[0] === 0x51 // Q
    && bytes[1] === 0x41 // A
    && bytes[2] === 0x41 // A
    && bytes[3] === 0x31 // 1
}

export function isQuaAudioBank(bytes: Uint8Array): boolean {
  return bytes.byteLength >= 4
    && bytes[0] === 0x51 // Q
    && bytes[1] === 0x41 // A
    && bytes[2] === 0x41 // A
    && bytes[3] === 0x42 // B
}

export function isQuaAudioPointer(bytes: Uint8Array): boolean {
  return bytes.byteLength >= 24
    && bytes[0] === 0x51 // Q
    && bytes[1] === 0x41 // A
    && bytes[2] === 0x41 // A
    && bytes[3] === 0x52 // R
}

/**
 * Check whether an audio asset payload is handled natively by QuaAudio (`.qaa` or `QAAR` solid pointer).
 */
export function isQuaAudioPayload(bytes: Uint8Array): boolean {
  return isQuaAudio(bytes) || isQuaAudioPointer(bytes)
}

/**
 * Fast pure-JS inspection of a `.qaa` header (48 bytes) without invoking WASM.
 */
export function inspectQuaAudio(bytes: Uint8Array): QuaAudioHeaderInfo {
  if (!isQuaAudio(bytes) || bytes.byteLength < 48) {
    throw new Error('Invalid QuaAudio (.qaa) buffer')
  }
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength)
  const version = view.getUint8(4)
  const flags = view.getUint8(5)
  const channels = view.getUint8(6)
  const sampleRate = view.getUint32(8, true)
  const totalSamples = Number(view.getBigUint64(12, true))
  const leadingSilentSamples = Number(view.getBigUint64(20, true))
  const trailingSilentSamples = Number(view.getBigUint64(28, true))
  const modeParam = view.getUint32(36, true)
  const isLossy = (flags & 0x01) !== 0

  return {
    format: 'QAA',
    version,
    mode: isLossy ? 'lossy' : 'lossless',
    targetRatio: isLossy ? modeParam / 100 : undefined,
    solidClusters: (flags & 0x02) !== 0,
    precision: codeToPrecision((flags >> 2) & 0x07),
    channels,
    sampleRate,
    totalSamples,
    leadingSilentSamples,
    trailingSilentSamples,
    durationSeconds: sampleRate > 0 ? totalSamples / sampleRate : 0,
    encodedBytes: bytes.byteLength,
  }
}

/**
 * Parse a `QAAR` solid-bank pointer stub stored inside a QPK audio asset entry.
 */
export function parseQuaAudioPointer(bytes: Uint8Array): QuaAudioPointerInfo {
  if (!isQuaAudioPointer(bytes)) {
    throw new Error('Invalid QuaAudio pointer (QAAR)')
  }
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength)
  const version = view.getUint8(4)
  if (version !== 1 && version !== 2) {
    throw new Error(`Unsupported QAAR pointer version: ${version}`)
  }
  const channels = view.getUint8(5)
  const precision = codeToPrecision(view.getUint8(6))
  const sampleRate = view.getUint32(8, true)
  const totalSamples = Number(view.getBigUint64(12, true))
  const bankLen = view.getUint16(20, true)
  const keyLen = view.getUint16(22, true)
  if (bytes.byteLength < 24 + bankLen + keyLen) {
    throw new Error('Truncated QAAR pointer payload')
  }
  const bankPath = decodeUtf8(bytes.subarray(24, 24 + bankLen))
  const trackKey = decodeUtf8(bytes.subarray(24 + bankLen, 24 + bankLen + keyLen))
  return {
    bankPath,
    trackKey,
    sampleRate,
    channels,
    precision,
    totalSamples,
    durationSeconds: sampleRate > 0 ? totalSamples / sampleRate : 0,
  }
}

/**
 * Create a deterministic `QAAR` pointer stub referencing `(bankPath, trackKey)`.
 */
export function createQuaAudioPointer(info: Omit<QuaAudioPointerInfo, 'durationSeconds'>): Uint8Array {
  const bankBytes = encodeUtf8(info.bankPath)
  const keyBytes = encodeUtf8(info.trackKey)
  const out = new Uint8Array(24 + bankBytes.byteLength + keyBytes.byteLength)
  const view = new DataView(out.buffer)
  out[0] = 0x51 // Q
  out[1] = 0x41 // A
  out[2] = 0x41 // A
  out[3] = 0x52 // R
  // Version 2 is only needed for precisions that version 1 readers cannot represent.
  view.setUint8(4, info.precision === 'int32' ? 2 : 1)
  view.setUint8(5, info.channels)
  view.setUint8(6, precisionToCode(info.precision))
  view.setUint8(7, 0)
  view.setUint32(8, info.sampleRate, true)
  view.setBigUint64(12, BigInt(Math.max(0, Math.round(info.totalSamples))), true)
  view.setUint16(20, bankBytes.byteLength, true)
  view.setUint16(22, keyBytes.byteLength, true)
  out.set(bankBytes, 24)
  out.set(keyBytes, 24 + bankBytes.byteLength)
  return out
}
