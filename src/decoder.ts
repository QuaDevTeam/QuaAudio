import type { DecodedQuaAudio, PlanarFloatDecodeView, QuaAudioStreamHandle } from './decoder-core.js'
import type { QuaAudioDecoderExports } from './wasm-shared.js'
import { decodeBytes, decodePlanar, decodePlanarTrack, decodeTrack, openStream } from './decoder-core.js'
import { QUAAUDIO_WASM_BASE64, QUAAUDIO_WASM_BYTE_LENGTH } from './wasm-decoder.generated.js'
import { decodeBase64Universal } from './wasm-shared.js'

export type { DecodedQuaAudio } from './decoder-core.js'
export { encodeDecodedToWav, unmountSolidBank } from './decoder-core.js'

let pending: Promise<QuaAudioDecoderExports> | undefined

function initDecoder(): Promise<QuaAudioDecoderExports> {
  if (!pending) {
    const bytes = decodeBase64Universal(QUAAUDIO_WASM_BASE64, QUAAUDIO_WASM_BYTE_LENGTH)
    pending = WebAssembly.instantiate(new Uint8Array(bytes), {}).then(
      result => result.instance.exports as QuaAudioDecoderExports,
    )
  }
  return pending
}

export async function decodeQuaAudio(qaaBytes: Uint8Array): Promise<DecodedQuaAudio> {
  return decodeBytes(await initDecoder(), qaaBytes)
}

export async function decodeSolidBankTrack(
  bankBytes: Uint8Array,
  trackKey: string,
): Promise<DecodedQuaAudio> {
  return decodeTrack(await initDecoder(), bankBytes, trackKey)
}

export type { PlanarFloatDecodeView, QuaAudioStreamHandle } from './decoder-core.js'

/** Channel views borrow WASM memory only for the synchronous duration of consume. */
export async function decodeQuaAudioPlanarToConsumer<T>(
  qaaBytes: Uint8Array,
  consume: (view: PlanarFloatDecodeView) => T,
): Promise<T> {
  return decodePlanar(await initDecoder(), qaaBytes, consume)
}

export async function decodeSolidBankTrackPlanarToConsumer<T>(
  bankBytes: Uint8Array,
  trackKey: string,
  consume: (view: PlanarFloatDecodeView) => T,
): Promise<T> {
  return decodePlanarTrack(await initDecoder(), bankBytes, trackKey, consume)
}

export async function openQuaAudioStream(qaaBytes: Uint8Array): Promise<QuaAudioStreamHandle> {
  return openStream(await initDecoder(), qaaBytes)
}
