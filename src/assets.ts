import {
  decodeQuaAudio,
  decodeSolidBankTrack,
  encodeDecodedToWav,
} from './decoder.js'
import {
  isQuaAudio,
  isQuaAudioPointer,
  parseQuaAudioPointer,
} from './header.js'

export interface QuaAudioAssetResolveOptions {
  /**
   * Load raw `data` domain bytes from the same mounted bundle/package when resolving a `QAAR` solid pointer.
   */
  loadDataAsset?: (dataAssetName: string) => Promise<Uint8Array>
}

/**
 * Resolve any `.qaa` or `QAAR` asset into a standard PCM WAV `Uint8Array` for legacy hosts
 * (such as generic `<audio>` elements or platforms without direct Float32 buffer injection).
 */
export async function resolveQuaAudioToWavBytes(
  bytes: Uint8Array,
  options: QuaAudioAssetResolveOptions = {},
): Promise<Uint8Array> {
  if (isQuaAudio(bytes)) {
    return encodeDecodedToWav(await decodeQuaAudio(bytes))
  }
  if (isQuaAudioPointer(bytes)) {
    if (!options.loadDataAsset) {
      throw new Error('Resolving a QAAR solid pointer requires options.loadDataAsset.')
    }
    const ptr = parseQuaAudioPointer(bytes)
    const dataName = ptr.bankPath.replace(/^data\//, '')
    const bankBytes = await options.loadDataAsset(dataName)
    return encodeDecodedToWav(await decodeSolidBankTrack(bankBytes, ptr.trackKey))
  }
  return bytes
}
