import { describe, expect, it } from 'vitest'
import * as playback from '../src/decoder.js'
import {
  buildSolidBankFromWavs,
  createQuaAudioPointer,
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

  it('round-trips float32 and int32 PCM bit-exactly through QAA and WAV', async () => {
    const n = 30000
    const floats = new Float32Array(n * 2)
    for (let i = 0; i < n; i++) {
      const v = 0.6 * Math.sin(i * 0.031) + 0.2 * Math.sin(i * 0.37 + 1)
      floats[2 * i] = v
      floats[2 * i + 1] = v * 0.5 + 1e-7 * Math.sin(i)
    }
    const bits = new Int32Array(floats.buffer)
    floats[10] = -0
    floats[11] = Number.POSITIVE_INFINITY
    floats[12] = Number.NEGATIVE_INFINITY
    floats[13] = 1.5e-42 // denormal
    floats[14] = 3.5 // beyond [-1, 1]
    bits[15] = 0x7FC00123 // NaN with payload
    const stereo = { sampleRate: 44100, channels: 2 }
    const qaa = await encodePcmToQuaAudio(floats, stereo)
    const header = inspectQuaAudio(qaa)
    expect(header.precision).toBe('float32')
    expect(header.version).toBe(2)
    expect(qaa.length).toBeLessThan(floats.byteLength / 2)
    const decoded = await playback.decodeQuaAudio(qaa)
    expect(decoded.precision).toBe('float32')
    sameBytes(decoded.exactPcmI32!, bits)
    expect(Object.is(decoded.interleavedF32[10], -0)).toBe(true)
    const wavBytes = encodeDecodedToWav(decoded)
    sameBytes(wavBytes.subarray(44), floats)
    sameBytes(await encodeWavToQuaAudio(wavBytes), qaa)

    const ints = Int32Array.from({ length: n }, (_, i) =>
      Math.round(Math.sin(i * 0.05) * 2e9) + (i % 7) - 3)
    const qaa32 = await encodePcmToQuaAudio(ints, { ...format, precision: 'int32' })
    expect(inspectQuaAudio(qaa32).precision).toBe('int32')
    const dec32 = await decodeQuaAudio(qaa32)
    sameBytes(dec32.exactPcmI32!, ints)
    const wav32 = encodeDecodedToWav(dec32)
    expect(new DataView(wav32.buffer).getUint16(34, true)).toBe(32)
    sameBytes(wav32.subarray(44), ints)
    sameBytes(await encodeWavToQuaAudio(wav32), qaa32)

    const pointer = { bankPath: 'b.qaab', trackKey: 'k', sampleRate: 48000, channels: 1, totalSamples: n }
    expect(parseQuaAudioPointer(createQuaAudioPointer({ ...pointer, precision: 'int32' })).precision).toBe('int32')
    expect(createQuaAudioPointer({ ...pointer, precision: 'int16' })[4]).toBe(1)

    // Verify zero-copy planar & streaming decoders on v2 lossless float32/int32 and raw-only TD banks.
    await playback.decodeQuaAudioPlanarToConsumer(qaa, view => {
      expect(view.channels).toBe(2)
      expect(view.totalSamples).toBe(n)
      sameBytes(view.getChannelView(0), decoded.channelData[0]!)
      sameBytes(view.getChannelView(1), decoded.channelData[1]!)
    })
    const stream = await playback.openQuaAudioStream(qaa)
    try {
      stream.readPlanarFramesToConsumer(64, (frames, getChannelView) => {
        expect(frames).toBe(64)
        sameBytes(getChannelView(0), decoded.channelData[0]!.subarray(0, 64))
        sameBytes(getChannelView(1), decoded.channelData[1]!.subarray(0, 64))
      })
    }
    finally {
      stream.close()
    }
    const bank = await buildSolidBankFromWavs([
      { key: 'f32', wavBytes },
      { key: 'i32', wavBytes: wav32 },
    ])
    try {
      await playback.decodeSolidBankTrackPlanarToConsumer(bank, 'f32', view => {
        expect(view.channels).toBe(2)
        expect(view.totalSamples).toBe(n)
        sameBytes(view.getChannelView(0), decoded.channelData[0]!)
        sameBytes(view.getChannelView(1), decoded.channelData[1]!)
      })
      await playback.decodeSolidBankTrackPlanarToConsumer(bank, 'i32', view => {
        expect(view.channels).toBe(1)
        expect(view.totalSamples).toBe(n)
        sameBytes(view.getChannelView(0), dec32.channelData[0]!)
      })
    }
    finally {
      await playback.unmountSolidBank(bank)
    }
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

    const qLow = await encodePcmToQuaAudio(samples, { ...format, channels: 2, mode: 'lossy', quality: 0.3 })
    const qHigh = await encodePcmToQuaAudio(samples, { ...format, channels: 2, mode: 'lossy', quality: 0.85 })
    expect(qLow.byteLength).toBeLessThan(qHigh.byteLength)
    expect(inspectQuaAudio(qHigh).mode).toBe('lossy')
    expect((await playback.decodeQuaAudio(qHigh)).totalSamples).toBe(samples.length / 2)
    await expect(encodePcmToQuaAudio(samples, {
      ...format, channels: 2, mode: 'lossy', quality: 1.5,
    })).rejects.toThrow(/quality/)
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
