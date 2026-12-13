import type { DecodedQuaAudio } from './decoder.js'
import { decodeQuaAudioPlanarToConsumer, decodeSolidBankTrackPlanarToConsumer, openQuaAudioStream } from './decoder.js'
import { inspectQuaAudio, isQuaAudio, isQuaAudioPayload, isQuaAudioPointer, parseQuaAudioPointer } from './header.js'

export { inspectQuaAudio, isQuaAudio, isQuaAudioPayload, isQuaAudioPointer }

export interface AudioBufferFactoryContext {
  createBuffer: (numberOfChannels: number, length: number, sampleRate: number) => AudioBuffer
}

export type SolidBankLoader = (bankDataAssetPath: string) => Promise<Uint8Array>

function writeChannelViewsToAudioBuffer(
  context: AudioBufferFactoryContext,
  channels: number,
  totalSamples: number,
  sampleRate: number,
  getChannelView: (channel: number) => Float32Array,
): AudioBuffer {
  const length = Math.max(1, totalSamples)
  const buffer = context.createBuffer(channels, length, sampleRate)
  if (totalSamples === 0) {
    return buffer
  }
  for (let c = 0; c < channels; c++) {
    const src = getChannelView(c)
    if (typeof buffer.getChannelData === 'function') {
      buffer.getChannelData(c).set(src)
    }
    else if (typeof buffer.copyToChannel === 'function') {
      const copy = new Float32Array(src.length)
      copy.set(src)
      buffer.copyToChannel(copy, c, 0)
    }
  }
  return buffer
}

/**
 * Convert `DecodedQuaAudio` directly into a full-precision 32-bit float `AudioBuffer`,
 * bypassing browser MP3/Ogg resampler and codec lowpass filters.
 */
export function createAudioBufferFromDecoded(
  context: AudioBufferFactoryContext,
  decoded: DecodedQuaAudio,
): AudioBuffer {
  return writeChannelViewsToAudioBuffer(
    context,
    decoded.channels,
    decoded.totalSamples,
    decoded.sampleRate,
    c => decoded.channelData[c]!,
  )
}

/**
 * Decode either a standalone `.qaa` track OR a `QAAR` pointer referencing a `.qaab` solid bank
 * directly into a WebAudio `AudioBuffer` with zero intermediate JS PCM allocations.
 */
export async function decodeQuaAudioToAudioBuffer(
  context: AudioBufferFactoryContext,
  bytes: Uint8Array,
  loadBankBytes?: SolidBankLoader,
): Promise<AudioBuffer> {
  if (isQuaAudio(bytes)) {
    return await decodeQuaAudioPlanarToConsumer(bytes, view =>
      writeChannelViewsToAudioBuffer(context, view.channels, view.totalSamples, view.sampleRate, view.getChannelView))
  }

  if (isQuaAudioPointer(bytes)) {
    if (!loadBankBytes) {
      throw new Error('QuaAudio solid bank pointer (QAAR) requires a loadBankBytes callback.')
    }
    const ptr = parseQuaAudioPointer(bytes)
    const bankAssetName = ptr.bankPath.replace(/^data\//, '')
    const bankBytes = await loadBankBytes(bankAssetName)
    return await decodeSolidBankTrackPlanarToConsumer(bankBytes, ptr.trackKey, view =>
      writeChannelViewsToAudioBuffer(context, view.channels, view.totalSamples, view.sampleRate, view.getChannelView))
  }

  throw new Error('Payload is neither a QAA1 stream nor a QAAR solid bank pointer.')
}

export interface QuaAudioWebStream {
  readonly sampleRate: number
  readonly channels: number
  readonly totalSamples: number
  readonly durationSeconds: number
  readonly closed: boolean
  seekSeconds: (seconds: number) => void
  seekToSample: (sampleIndex: number) => void
  readChunkAudioBuffer: (context: AudioBufferFactoryContext, maxFrames?: number) => AudioBuffer | null
  close: () => void
}

/**
 * Open a cluster-streaming `.qaa` WebAudio chunk reader (`O(1)` ~1s cluster working set in WASM,
 * zero full-track `AudioBuffer` allocation) for long BGM and ambient tracks.
 */
export async function openQuaAudioWebStream(qaaBytes: Uint8Array): Promise<QuaAudioWebStream> {
  const handle = await openQuaAudioStream(qaaBytes)
  const defaultChunkFrames = Math.max(4096, handle.sampleRate * 2) // 2-second AudioBuffer chunks
  return {
    sampleRate: handle.sampleRate,
    channels: handle.channels,
    totalSamples: handle.totalSamples,
    durationSeconds: handle.durationSeconds,
    get closed() {
      return handle.closed
    },
    seekSeconds(seconds: number) {
      const targetSample = Math.max(0, Math.round(seconds * handle.sampleRate))
      handle.seekToSample(targetSample)
    },
    seekToSample(sampleIndex: number) {
      handle.seekToSample(sampleIndex)
    },
    readChunkAudioBuffer(context: AudioBufferFactoryContext, maxFrames = defaultChunkFrames): AudioBuffer | null {
      return handle.readPlanarFramesToConsumer(maxFrames, (frames, getChannelView) => {
        if (frames <= 0) {
          return null
        }
        return writeChannelViewsToAudioBuffer(context, handle.channels, frames, handle.sampleRate, getChannelView)
      })
    },
    close() {
      handle.close()
    },
  }
}
