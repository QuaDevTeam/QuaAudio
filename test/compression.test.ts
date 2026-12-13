import { describe, expect, it } from 'vitest'
import * as playback from '../src/decoder.js'
import {
  buildSolidBankFromWavs,
  decodeQuaAudio,
  decodeSolidBankTrack,
  encodeDecodedToWav,
  encodePcmToQuaAudio,
  encodeWavToQuaAudio,
  inspectQuaAudio,
  parseQuaAudioPointer,
  unmountSolidBank,
} from '../src/index.js'
import { packAudioAssetsIntoSolidBank } from '../src/quack.js'
import { QUAAUDIO_WASM_BASE64 } from '../src/wasm-decoder.generated.js'

const format = { sampleRate: 48000, channels: 1 }
const pcm = Int16Array.from({ length: 48000 }, (_, i) => {
  const phase = 2 * Math.PI * 220 * i / format.sampleRate
  return Math.round(Math.sin(phase) * 10000 + Math.sin(2 * phase) * 5000)
})

function wav(samples: Int16Array) {
  const floats = Float32Array.from(samples, x => x / 32768)
  return encodeDecodedToWav({
    ...format,
    mode: 'lossless',
    precision: 'int16',
    totalSamples: samples.length,
    durationSeconds: samples.length / format.sampleRate,
    interleavedF32: floats,
    channelData: [floats],
    exactPcmI32: Int32Array.from(samples),
  })
}

function sameBytes(a: ArrayBufferView, b: ArrayBufferView) {
  const bytes = (x: ArrayBufferView) => Buffer.from(x.buffer, x.byteOffset, x.byteLength)
  expect(bytes(a).equals(bytes(b))).toBe(true)
}

describe('encoder compression levels and playback-only WASM', () => {
  it('omits the encoder and bank builder from the playback module', () => {
    const mod = new WebAssembly.Module(Buffer.from(QUAAUDIO_WASM_BASE64, 'base64'))
    const names = WebAssembly.Module.exports(mod).map(e => e.name)
    expect(names).toContain('qaa_decode_bytes')
    expect(names).toContain('qaa_decode_mounted_bank_track')
    expect(names.some(name => /^qaa_(encode|build)/.test(name))).toBe(false)
  })

  it('preserves lossless PCM across encoders, levels and decoders', async () => {
    const baseline = await encodePcmToQuaAudio(pcm, format)
    sameBytes(baseline, await encodeWavToQuaAudio(wav(pcm), { compressionLevel: 'standard' }))
    const high = await encodeWavToQuaAudio(wav(pcm), { compressionLevel: 'high' })
    expect(high.length).toBeLessThan(baseline.length)
    sameBytes(high, await encodePcmToQuaAudio(pcm, { ...format, compressionLevel: 'high' }))
    sameBytes((await playback.decodeQuaAudio(high)).exactPcmI32!, Int32Array.from(pcm))
    const pcm24 = Int32Array.from(pcm, (v, i) => (v << 8) + (i & 255))
    const high24 = await encodePcmToQuaAudio(pcm24, { ...format, compressionLevel: 'high' })
    sameBytes((await playback.decodeQuaAudio(high24)).exactPcmI32!, pcm24)
    await expect(encodeWavToQuaAudio(wav(pcm), {
      compressionLevel: 'typo' as 'standard',
    })).rejects.toThrow(/compression level/)
  })

  it('preserves VBR float bits for both window sizes and all benchmark ratios', async () => {
    const samples = Float32Array.from({ length: 140000 }, (_, i) =>
      (pcm[i % pcm.length]! / 32768) + 0.123 * Math.sin(i * 1.93))
    for (const solid of [false, true]) {
      for (const targetRatio of [12, 16, 24]) {
        const opts = { ...format, channels: 2, solid, targetRatio, mode: 'lossy' as const }
        const standard = await encodePcmToQuaAudio(samples, opts)
        const high = await encodePcmToQuaAudio(samples, { ...opts, compressionLevel: 'high' })
        expect(high.length).toBeLessThanOrEqual(standard.length)
        expect(inspectQuaAudio(high).targetRatio).toBe(targetRatio)
        const ref = await decodeQuaAudio(standard)
        sameBytes((await playback.decodeQuaAudio(high)).interleavedF32, ref.interleavedF32)
      }
    }
  })

  it('keeps aliases addressable across mounts and forwards the level through Quack', async () => {
    const wavBytes = wav(pcm)
    const assets = ['a.wav', 'b.wav'].map(name => ({
      name, relativePath: name, path: name, hash: '', type: 'audio', locales: ['default'],
      size: wavBytes.length, content: wavBytes,
    }))
    const packed = await packAudioAssetsIntoSolidBank(assets, { compressionLevel: 'high' })
    const bank = packed[2]!.content
    const keys = packed.slice(0, 2).map(a => parseQuaAudioPointer(a.content).trackKey)
    expect(new Set(keys).size).toBe(2)
    const tracks = keys.map(key => ({ key, wavBytes }))
    sameBytes(bank, await buildSolidBankFromWavs(tracks, undefined, 'high'))
    expect(bank.length).toBeLessThan((await buildSolidBankFromWavs(tracks)).length)
    const expected = Int32Array.from(pcm)
    sameBytes((await playback.decodeSolidBankTrack(bank, keys[0]!)).exactPcmI32!, expected)
    sameBytes((await decodeSolidBankTrack(bank, keys[1]!)).exactPcmI32!, expected)
    await unmountSolidBank(bank)
    sameBytes((await decodeSolidBankTrack(bank, keys[0]!)).exactPcmI32!, expected)
    await playback.unmountSolidBank(bank)
    const single = await packAudioAssetsIntoSolidBank(assets, {
      compressionLevel: 'high', solidBank: false,
    })
    sameBytes(single[0]!.content, await encodeWavToQuaAudio(wavBytes, { compressionLevel: 'high' }))
  })
})
