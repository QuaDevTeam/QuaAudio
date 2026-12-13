import type { DecodedQuaAudio } from './decoder.js'
import {
  decodeQuaAudio,
  decodeSolidBankTrack,
} from './decoder.js'
import {
  isQuaAudio,
  isQuaAudioPayload,
  isQuaAudioPointer,
  parseQuaAudioPointer,
} from './header.js'

export { isQuaAudioPayload }

export interface AudioBufferFactoryContext {
  createBuffer: (numberOfChannels: number, length: number, sampleRate: number) => AudioBuffer
}

export type SolidBankLoader = (bankDataAssetPath: string) => Promise<Uint8Array>

/**
 * Convert `DecodedQuaAudio` directly into a full-precision 32-bit float `AudioBuffer`,
 * bypassing browser MP3/Ogg resampler and codec lowpass filters.
 */
export function createAudioBufferFromDecoded(
  context: AudioBufferFactoryContext,
  decoded: DecodedQuaAudio,
): AudioBuffer {
  const length = Math.max(1, decoded.totalSamples)
  const buffer = context.createBuffer(decoded.channels, length, decoded.sampleRate)
  if (decoded.totalSamples === 0) {
    return buffer
  }
  for (let c = 0; c < decoded.channels; c++) {
    const src = decoded.channelData[c]!
    if (typeof buffer.copyToChannel === 'function') {
      const copy = new Float32Array(src.length)
      copy.set(src)
      buffer.copyToChannel(copy, c, 0)
    }
    else {
      buffer.getChannelData(c).set(src)
    }
  }
  return buffer
}

/**
 * Decode either a standalone `.qaa` track OR a `QAAR` pointer referencing a `.qaab` solid bank
 * directly into a WebAudio `AudioBuffer`.
 */
export async function decodeQuaAudioToAudioBuffer(
  context: AudioBufferFactoryContext,
  bytes: Uint8Array,
  loadBankBytes?: SolidBankLoader,
): Promise<AudioBuffer> {
  if (isQuaAudio(bytes)) {
    const decoded = await decodeQuaAudio(bytes)
    return createAudioBufferFromDecoded(context, decoded)
  }

  if (isQuaAudioPointer(bytes)) {
    if (!loadBankBytes) {
      throw new Error('QuaAudio solid bank pointer (QAAR) requires a loadBankBytes callback.')
    }
    const ptr = parseQuaAudioPointer(bytes)
    const bankAssetName = ptr.bankPath.replace(/^data\//, '')
    const bankBytes = await loadBankBytes(bankAssetName)
    const decoded = await decodeSolidBankTrack(bankBytes, ptr.trackKey)
    return createAudioBufferFromDecoded(context, decoded)
  }

  throw new Error('Payload is neither a QAA1 stream nor a QAAR solid bank pointer.')
}
