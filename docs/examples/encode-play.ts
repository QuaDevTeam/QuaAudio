import { encodePcmToQuaAudio, inspectQuaAudio } from '@quajs/quaaudio';
import { decodeQuaAudioToAudioBuffer } from '@quajs/quaaudio/web-audio';

export async function encodeAndPlay(
  pcm: Int16Array,
  audioCtx: AudioContext,
  loadBank: (name: string) => Promise<Uint8Array>,
) {
  const lossless = await encodePcmToQuaAudio(pcm, { sampleRate: 48000, channels: 2 });
  const spatialVbr = await encodePcmToQuaAudio(pcm, {
    sampleRate: 48000,
    channels: 2,
    mode: 'lossy',
    targetRatio: 12,
  });
  const header = inspectQuaAudio(spatialVbr);
  // Decodes standalone .qaa payloads or 48-byte QAAR solid-bank pointers
  const buffer = await decodeQuaAudioToAudioBuffer(audioCtx, lossless, loadBank);
  return { header, buffer };
}
