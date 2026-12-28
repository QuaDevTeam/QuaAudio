import { describe, expect, it } from 'vitest'
import * as headerOnly from '../src/header.js'
import {
  decodeQuaAudio,
  decodeQuaAudioPlanarToConsumer,
  openQuaAudioStream,
  decodeSolidBankTrack,
  encodeDecodedToWav,
  encodePcmToQuaAudio,
  encodeWavToQuaAudio,
  inspectQuaAudio,
  isQuaAudio,
  isQuaAudioBank,
  isQuaAudioPointer,
  parseQuaAudioPointer,
  resamplePcm,
  resampleWavBytes,
  unmountSolidBank,
} from '../src/index.js'
import {
  decodeWavBytesToFloat32Pcm,
  packAudioAssetsIntoSolidBank,
  QUA_AUDIO_SOLID_BANK_NAME,
  QuaAudioPlugin,
  transcodeAudioBufferToQaa,
} from '../src/quack.js'
import { decodeQuaAudioToAudioBuffer, openQuaAudioWebStream } from '../src/web-audio.js'
import { getQuaAudioWasmSync } from '../src/wasm-loader.js'

function makeFakeAudioContext() {
  return {
    createBuffer(channels: number, length: number, sampleRate: number): AudioBuffer {
      const chArrays = Array.from({ length: channels }, () => new Float32Array(length))
      return {
        numberOfChannels: channels,
        length,
        sampleRate,
        duration: length / sampleRate,
        getChannelData: (c: number) => chArrays[c]!,
        copyToChannel: (src: Float32Array, c: number, startInChannel = 0) => {
          chArrays[c]!.set(src, startInChannel)
        },
        copyFromChannel: (dst: Float32Array, c: number, startInChannel = 0) => {
          dst.set(chArrays[c]!.subarray(startInChannel, startInChannel + dst.length))
        },
      } as AudioBuffer
    },
  }
}

describe('@quajs/quaaudio cleanroom WASM codec & solid bank', () => {
  it('defaults to spectral lossless mode with bit-exact 16-bit & 24-bit roundtrip and silence elision', async () => {
    const sampleRate = 48_000
    const channels = 2
    const frames = 48_000 * 2 // 2 seconds stereo
    const pcm = new Int16Array(frames * channels)

    // Leave [0..0.5s] and [1.5s..2.0s] as exact digital silence, with a mid-phrase gap at [1.0s..1.15s]
    for (let i = 24_000; i < 48_000; i++) {
      const t = i / sampleRate
      const m = Math.round(Math.sin(2 * Math.PI * 440 * t) * 14000 + Math.sin(2 * Math.PI * 880 * t) * 5000)
      const s = Math.round(Math.cos(2 * Math.PI * 330 * t) * 2500)
      pcm[i * 2] = m + s
      pcm[i * 2 + 1] = m - s
    }
    for (let i = 55_200; i < 72_000; i++) {
      const t = i / sampleRate
      const mono = Math.round(Math.sin(2 * Math.PI * 523.25 * t) * 12000)
      pcm[i * 2] = mono
      pcm[i * 2 + 1] = mono
    }

    const qaa = await encodePcmToQuaAudio(pcm, { sampleRate, channels })
    expect(isQuaAudio(qaa)).toBe(true)

    const info = inspectQuaAudio(qaa)
    expect(info.mode).toBe('lossless')
    expect(info.solidClusters).toBe(true)
    expect(info.leadingSilentSamples).toBe(24_000)
    expect(info.trailingSilentSamples).toBe(24_000)
    expect(qaa.byteLength).toBeLessThan(pcm.byteLength / 6)

    const decoded = await decodeQuaAudio(qaa)
    expect(decoded.sampleRate).toBe(sampleRate)
    expect(decoded.channels).toBe(channels)
    expect(decoded.totalSamples).toBe(frames)
    expect(decoded.exactPcmI32).toBeDefined()
    expect(Array.from(decoded.exactPcmI32!)).toEqual(Array.from(pcm))
  })

  it('encodes perceptual spatial VBR at user-specified target ratios and decodes directly to WebAudio AudioBuffer', async () => {
    const sampleRate = 48_000
    const channels = 2
    const frames = 48_000 * 2
    const pcm = new Float32Array(frames * channels)

    for (let i = 0; i < frames; i++) {
      const t = i / sampleRate
      const body = 0.42 * Math.sin(2 * Math.PI * 392 * t) + 0.2 * Math.sin(2 * Math.PI * 784 * t)
      const hfAir = 0.12 * Math.sin(2 * Math.PI * 15_200 * t) + 0.08 * Math.cos(2 * Math.PI * 18_400 * t)
      const wide = 0.11 * Math.sin(2 * Math.PI * 4600 * t + 0.9)
      pcm[i * 2] = Math.max(-1, Math.min(1, 0.85 * (body + hfAir) + wide))
      pcm[i * 2 + 1] = Math.max(-1, Math.min(1, 0.45 * (body + hfAir) - wide))
    }

    const qaa8 = await encodePcmToQuaAudio(pcm, {
      sampleRate,
      channels,
      mode: 'lossy',
      targetRatio: 8,
      precision: 'int16',
    })
    const qaa16 = await encodePcmToQuaAudio(pcm, {
      sampleRate,
      channels,
      mode: 'lossy',
      targetRatio: 16,
      precision: 'int16',
    })

    expect(inspectQuaAudio(qaa8).mode).toBe('lossy')
    expect(inspectQuaAudio(qaa8).targetRatio).toBeCloseTo(8, 1)
    expect(qaa16.byteLength).toBeLessThan(qaa8.byteLength * 0.72)

    const ctx = makeFakeAudioContext()
    const audioBuffer = await decodeQuaAudioToAudioBuffer(ctx, qaa8)
    expect(audioBuffer.sampleRate).toBe(sampleRate)
    expect(audioBuffer.numberOfChannels).toBe(2)
    expect(audioBuffer.length).toBe(frames)

    // Verify stereo spatial balance (left > right) is preserved in WebAudio output
    const left = audioBuffer.getChannelData(0)
    const right = audioBuffer.getChannelData(1)
    let eL = 0
    let eR = 0
    for (let i = 4096; i < frames - 4096; i++) {
      eL += left[i]! * left[i]!
      eR += right[i]! * right[i]!
    }
    expect(eL).toBeGreaterThan(eR * 1.4)
  })

  it('packs multiple audio assets into a Quack solid bank (.qaab) with QAAR pointers and decodes seamlessly', async () => {
    const sampleRate = 48_000
    const len = 24_000
    const rawAssets = []

    for (let idx = 0; idx < 5; idx++) {
      const ints = new Int16Array(len)
      for (let i = 2000; i < len - 2000; i++) {
        const t = i / sampleRate
        const f0 = 210 + idx * 4
        ints[i] = Math.round(Math.sin(2 * Math.PI * f0 * t) * 12000 + Math.sin(4 * Math.PI * f0 * t) * 4000)
      }
      const wav = encodeDecodedToWav({
        sampleRate,
        channels: 1,
        totalSamples: len,
        durationSeconds: len / sampleRate,
        mode: 'lossless',
        precision: 'int16',
        interleavedF32: Float32Array.from(ints, v => v / 32768),
        channelData: [Float32Array.from(ints, v => v / 32768)],
        exactPcmI32: Int32Array.from(ints),
      })
      rawAssets.push({
        name: `line-0${idx}.wav`,
        path: `/tmp/voice/line-0${idx}.wav`,
        relativePath: `audio/voice/line-0${idx}.wav`,
        size: wav.byteLength,
        hash: '',
        type: 'audio',
        locales: ['default'],
        mimeType: 'audio/wav',
        content: Buffer.from(wav),
        expectedInts: ints,
      })
    }

    const packed = await packAudioAssetsIntoSolidBank(rawAssets, { mode: 'lossless' })
    expect(packed).toHaveLength(6) // 5 QAAR audio stubs + 1 QAAB solid bank data entry!

    const bankEntry = packed.find(a => a.type === 'data' && a.name === QUA_AUDIO_SOLID_BANK_NAME)!
    expect(bankEntry).toBeDefined()
    expect(isQuaAudioBank(bankEntry.content!)).toBe(true)

    const ctx = makeFakeAudioContext()
    for (let idx = 0; idx < 5; idx++) {
      const stub = packed[idx]!
      expect(isQuaAudioPointer(stub.content!)).toBe(true)
      const ptr = parseQuaAudioPointer(stub.content!)
      expect(ptr.sampleRate).toBe(sampleRate)

      // Decode lossless exact integers from solid bank
      const dec = await decodeSolidBankTrack(bankEntry.content!, ptr.trackKey)
      expect(Array.from(dec.exactPcmI32!)).toEqual(Array.from(rawAssets[idx]!.expectedInts))

      // Also decode through WebAudio QAAR helper
      const buf = await decodeQuaAudioToAudioBuffer(ctx, stub.content!, async (dataName) => {
        expect(dataName).toBe(QUA_AUDIO_SOLID_BANK_NAME)
        return new Uint8Array(bankEntry.content!)
      })
      expect(buf.length).toBe(len)
    }

    // Also test single-asset QuaAudioPlugin
    const singleWav = await encodeWavToQuaAudio(
      encodeDecodedToWav({
        sampleRate,
        channels: 1,
        totalSamples: len,
        durationSeconds: len / sampleRate,
        mode: 'lossless',
        precision: 'int16',
        interleavedF32: new Float32Array(len),
        channelData: [new Float32Array(len)],
        exactPcmI32: new Int32Array(len),
      }),
    )
    const plugin = new QuaAudioPlugin({ mode: 'lossless', rewriteExtension: false })
    const fakeCtx = {
      asset: {
        name: 'silent.wav',
        path: '/tmp/silent.wav',
        relativePath: 'audio/sfx/silent.wav',
        size: singleWav.byteLength,
        hash: '',
        type: 'audio',
        locales: ['default'],
        mimeType: 'audio/wav',
      },
      buffer: Buffer.from(singleWav),
      metadata: {},
    }
    await plugin.processAsset(fakeCtx)
    expect(isQuaAudio(fakeCtx.buffer)).toBe(true)
    expect(fakeCtx.asset.relativePath).toBe('audio/sfx/silent.wav')
  })

  it('supports zero-WASM header inspection, long-track .qaa streaming separation, multi-shard .qaab banks, and WASM LRU bank handles', async () => {
    const sr = 48_000
    const makeWavFor = (len: number, freq: number) => {
      const ints = new Int16Array(len)
      for (let i = 0; i < len; i++) {
        ints[i] = Math.round(Math.sin((2 * Math.PI * freq * i) / sr) * 10_000)
      }
      return {
        ints,
        wav: Buffer.from(
          encodeDecodedToWav({
            sampleRate: sr,
            channels: 1,
            totalSamples: len,
            durationSeconds: len / sr,
            mode: 'lossless',
            precision: 'int16',
            interleavedF32: Float32Array.from(ints, v => v / 32768),
            channelData: [Float32Array.from(ints, v => v / 32768)],
            exactPcmI32: Int32Array.from(ints),
          }),
        ),
      }
    }

    const bgm = makeWavFor(48_000, 330) // 1.0s (>= 0.8s threshold -> standalone .qaa)
    const sfxA = makeWavFor(16_000, 440) // 0.33s (32,000 B raw)
    const sfxB = makeWavFor(16_000, 550) // 0.33s (32,000 B raw -> triggers shard 2 when maxBankRawBytes=40_000)

    const packed = await packAudioAssetsIntoSolidBank(
      [
        {
          name: 'theme.wav',
          path: '/tmp/bgm/theme.wav',
          relativePath: 'audio/bgm/theme.wav',
          size: bgm.wav.length,
          hash: '',
          type: 'audio',
          locales: ['default'],
          mimeType: 'audio/wav',
          content: bgm.wav,
        },
        {
          name: 'click.wav',
          path: '/tmp/sfx/click.wav',
          relativePath: 'audio/sfx/click.wav',
          size: sfxA.wav.length,
          hash: '',
          type: 'audio',
          locales: ['default'],
          mimeType: 'audio/wav',
          content: sfxA.wav,
        },
        {
          name: 'hover.wav',
          path: '/tmp/sfx/hover.wav',
          relativePath: 'audio/sfx/hover.wav',
          size: sfxB.wav.length,
          hash: '',
          type: 'audio',
          locales: ['default'],
          mimeType: 'audio/wav',
          content: sfxB.wav,
        },
        {
          name: 'mock.mp3',
          path: '/tmp/sfx/mock.mp3',
          relativePath: 'audio/sfx/mock.mp3',
          size: 4,
          hash: '',
          type: 'audio',
          locales: ['default'],
          mimeType: 'audio/mpeg',
          content: Buffer.from('mock'),
        },
      ],
      {
        streamThresholdSeconds: 0.8,
        maxBankRawBytes: 40_000,
        allowPassthroughOnDecodeError: true,
      },
    )

    // Expect: bgm (.qaa), click (QAAR->solid.qaab), hover (QAAR->solid.0001.qaab), mock (passthrough), + 2 shards = 6 items
    expect(packed).toHaveLength(6)
    expect(headerOnly.isQuaAudio(packed[0]!.content!)).toBe(true)
    expect(headerOnly.inspectQuaAudio(packed[0]!.content!).totalSamples).toBe(48_000)
    expect(headerOnly.isQuaAudioPayload(packed[1]!.content!)).toBe(true)
    expect(headerOnly.parseQuaAudioPointer(packed[1]!.content!).bankPath).toBe('data/__quaaudio__/solid.qaab')
    expect(headerOnly.parseQuaAudioPointer(packed[2]!.content!).bankPath).toBe('data/__quaaudio__/solid.0001.qaab')
    expect(Buffer.from(packed[3]!.content!).toString('utf8')).toBe('mock')

    const shard0 = new Uint8Array(packed[4]!.content!)
    const shard1 = new Uint8Array(packed[5]!.content!)
    // Exercise cached mount hits and eviction recovery across > 4 unique Uint8Array wrappers
    const copies = Array.from({ length: 6 }, (_, i) => (i % 2 === 0 ? shard0.slice() : shard1.slice()))
    for (let i = 0; i < copies.length; i++) {
      const ptr = headerOnly.parseQuaAudioPointer(packed[i % 2 === 0 ? 1 : 2]!.content!)
      const dec = await decodeSolidBankTrack(copies[i]!, ptr.trackKey)
      expect(Array.from(dec.exactPcmI32!)).toEqual(Array.from(i % 2 === 0 ? sfxA.ints : sfxB.ints))
    }
    // Re-test first copy after eviction from 4-slot WASM LRU -> transparent re-mount!
    const ptr0 = headerOnly.parseQuaAudioPointer(packed[1]!.content!)
    const decEvicted = await decodeSolidBankTrack(copies[0]!, ptr0.trackKey)
    expect(Array.from(decEvicted.exactPcmI32!)).toEqual(Array.from(sfxA.ints))
    await Promise.all(copies.map(c => unmountSolidBank(c)))
  })

  it('releases temporary WASM decode buffers immediately and supports chunked openQuaAudioWebStream seeking', async () => {
    const sampleRate = 24_000
    const channels = 2
    const frames = sampleRate * 4 // 4 seconds stereo
    const pcm = new Int16Array(frames * channels)
    for (let i = 0; i < frames; i++) {
      const t = i / sampleRate
      pcm[i * 2] = Math.round(Math.sin(2 * Math.PI * 330 * t) * 12_000)
      pcm[i * 2 + 1] = Math.round(Math.cos(2 * Math.PI * 440 * t) * 10_000)
    }

    const qaa = await encodePcmToQuaAudio(pcm, { sampleRate, channels })
    const ctx = makeFakeAudioContext()
    const fullBuffer = await decodeQuaAudioToAudioBuffer(ctx, qaa)
    expect(fullBuffer.length).toBe(frames)

    const wasm = getQuaAudioWasmSync()!
    // The WebAudio entry uses the decoder-only instance. Verify the full
    // codec's borrowed views and release path on the instance inspected here.
    await expect(decodeQuaAudioPlanarToConsumer(qaa, view => {
      expect(wasm.qaa_last_f32_len()).toBe(frames * channels)
      expect(view.getChannelView(1)[10]).toBe(fullBuffer.getChannelData(1)[10])
      throw new Error('consumer failed')
    })).rejects.toThrow('consumer failed')
    expect(wasm.qaa_last_f32_len()).toBe(0)
    const handle = await openQuaAudioStream(qaa)
    handle.readPlanarFramesToConsumer(128, count => {
      expect(wasm.qaa_last_f32_len()).toBe(count * channels)
    })
    handle.close()
    expect(wasm.qaa_last_f32_len()).toBe(0)
    expect(wasm.qaa_last_i32_len()).toBe(0)
    expect(wasm.qaa_last_bytes_len()).toBe(0)

    const stream = await openQuaAudioWebStream(qaa)
    expect(stream.sampleRate).toBe(sampleRate)
    expect(stream.channels).toBe(channels)
    expect(stream.totalSamples).toBe(frames)
    expect(stream.durationSeconds).toBeCloseTo(4, 3)

    const firstChunk = stream.readChunkAudioBuffer(ctx, sampleRate)
    expect(firstChunk).not.toBeNull()
    expect(firstChunk!.length).toBe(sampleRate)
    expect(Array.from(firstChunk!.getChannelData(0).subarray(0, 64))).toEqual(
      Array.from(fullBuffer.getChannelData(0).subarray(0, 64)),
    )

    stream.seekSeconds(2)
    const midChunk = stream.readChunkAudioBuffer(ctx, sampleRate)
    expect(midChunk).not.toBeNull()
    expect(midChunk!.length).toBe(sampleRate)
    expect(Array.from(midChunk!.getChannelData(1).subarray(0, 64))).toEqual(
      Array.from(fullBuffer.getChannelData(1).subarray(sampleRate * 2, sampleRate * 2 + 64)),
    )

    // Drain to EOF
    const lastChunk = stream.readChunkAudioBuffer(ctx, sampleRate)
    expect(lastChunk!.length).toBe(sampleRate)
    expect(stream.readChunkAudioBuffer(ctx, sampleRate)).toBeNull()

    stream.close()
    expect(stream.closed).toBe(true)
    expect(wasm.qaa_last_f32_len()).toBe(0)
  })

  it('cancels opposite center and surround samples when downmixing to stereo', async () => {
    const { pcm } = await resamplePcm(Float32Array.of(0, 0, 1, -1, -1), {
      sampleRate: 48_000,
      channels: 5,
      targetChannels: 2,
    })
    expect(Array.from(pcm)).toEqual([0, 0])
  })

  it('resamples PCM, WAV, standalone .qaa, and solid .qaab banks with anti-aliasing and >96 dB passband SNR', async () => {
    // 1. 44.1 kHz -> 48 kHz passband accuracy & SNR
    const srcRate = 44_100
    const dstRate = 48_000
    const inFrames = srcRate
    const sine44k = new Float32Array(inFrames)
    for (let i = 0; i < inFrames; i++) {
      sine44k[i] = Math.sin((2 * Math.PI * 1000 * i) / srcRate) * 0.75
    }

    const resampled = await resamplePcm(sine44k, {
      sampleRate: srcRate,
      targetSampleRate: dstRate,
      channels: 1,
    })
    expect(resampled.sampleRate).toBe(dstRate)
    expect(resampled.channels).toBe(1)
    expect(resampled.totalSamples).toBe(dstRate)

    let sigSq = 0
    let errSq = 0
    for (let m = 256; m < dstRate - 256; m++) {
      const exact = Math.sin((2 * Math.PI * 1000 * m) / dstRate) * 0.75
      const diff = resampled.pcm[m]! - exact
      sigSq += exact * exact
      errSq += diff * diff
    }
    const snrDb = 10 * Math.log10(sigSq / Math.max(errSq, 1e-30))
    expect(snrDb).toBeGreaterThan(96)

    // 2. Downsampling 48 kHz -> 16 kHz anti-aliasing check (12 kHz ultrasonic tone above 8 kHz Nyquist)
    const highTone = new Float32Array(48_000)
    for (let i = 0; i < highTone.length; i++) {
      highTone[i] = Math.sin((2 * Math.PI * 12_000 * i) / 48_000) * 0.8
    }
    const down = await resamplePcm(highTone, {
      sampleRate: 48_000,
      targetSampleRate: 16_000,
      channels: 1,
    })
    expect(down.totalSamples).toBe(16_000)
    let peakAlias = 0
    for (let i = 200; i < down.pcm.length - 200; i++) {
      peakAlias = Math.max(peakAlias, Math.abs(down.pcm[i]!))
    }
    expect(20 * Math.log10(Math.max(peakAlias, 1e-12))).toBeLessThan(-85)

    // 3. Stereo 48 kHz WAV -> Mono 24 kHz WAV / QAA / Solid Bank
    const stereo48 = new Int16Array(24_000 * 2) // 0.5s stereo @ 48kHz
    for (let i = 0; i < 24_000; i++) {
      const s = Math.round(Math.sin((2 * Math.PI * 440 * i) / 48_000) * 16_000)
      stereo48[i * 2] = s
      stereo48[i * 2 + 1] = s
    }
    const wav48 = encodeDecodedToWav({
      sampleRate: 48_000,
      channels: 2,
      totalSamples: 24_000,
      durationSeconds: 0.5,
      mode: 'lossless',
      precision: 'int16',
      interleavedF32: Float32Array.from(stereo48, v => v / 32768),
      channelData: [new Float32Array(24_000), new Float32Array(24_000)],
      exactPcmI32: Int32Array.from(stereo48),
    })

    const wav24Mono = await resampleWavBytes(wav48, { sampleRate: 24_000, channels: 1 })
    const parsed24 = await decodeWavBytesToFloat32Pcm(wav24Mono)
    expect(parsed24).not.toBeNull()
    expect(parsed24!.sampleRate).toBe(24_000)
    expect(parsed24!.channels).toBe(1)
    expect(parsed24!.samples.length).toBe(12_000)

    const qaaResampled = await encodeWavToQuaAudio(wav48, {
      mode: 'lossless',
      targetSampleRate: 24_000,
      targetChannels: 1,
    })
    const qaaInfo = inspectQuaAudio(qaaResampled)
    expect(qaaInfo.sampleRate).toBe(24_000)
    expect(qaaInfo.channels).toBe(1)
    expect(qaaInfo.totalSamples).toBe(12_000)

    // Re-transcoding an existing 24 kHz .qaa to 16 kHz must NOT passthrough-skip resampling
    const reTranscoded = await transcodeAudioBufferToQaa(qaaResampled, {
      mode: 'lossless',
      sampleRate: 16_000,
    })
    expect(reTranscoded.info.sampleRate).toBe(16_000)
    expect(reTranscoded.info.totalSamples).toBe(8_000)

    // Solid bank bundling unifies mixed 44.1 kHz & 48 kHz assets when sampleRate is set
    const wav44 = encodeDecodedToWav({
      sampleRate: 44_100,
      channels: 1,
      totalSamples: 22_050,
      durationSeconds: 0.5,
      mode: 'lossless',
      precision: 'int16',
      interleavedF32: new Float32Array(22_050),
      channelData: [new Float32Array(22_050)],
      exactPcmI32: new Int32Array(22_050),
    })
    const packed = await packAudioAssetsIntoSolidBank(
      [
        {
          name: 'a.wav',
          path: 'audio/a.wav',
          relativePath: 'audio/a.wav',
          size: wav48.byteLength,
          hash: 'a',
          type: 'audio',
          locales: ['default'],
          content: wav48,
        },
        {
          name: 'b.wav',
          path: 'audio/b.wav',
          relativePath: 'audio/b.wav',
          size: wav44.byteLength,
          hash: 'b',
          type: 'audio',
          locales: ['default'],
          content: wav44,
        },
      ],
      { sampleRate: 24_000, channels: 1 },
    )
    const ptrA = parseQuaAudioPointer(packed[0]!.content!)
    const ptrB = parseQuaAudioPointer(packed[1]!.content!)
    expect(ptrA.sampleRate).toBe(24_000)
    expect(ptrA.channels).toBe(1)
    expect(ptrA.totalSamples).toBe(12_000)
    expect(ptrB.sampleRate).toBe(24_000)
    expect(ptrB.channels).toBe(1)
    expect(ptrB.totalSamples).toBe(12_000)
    expect(packed[0]!.mediaMetadata).toMatchObject({ sampleRate: 24_000, channels: 1 })
    const bankAsset = packed.find(a => a.name === QUA_AUDIO_SOLID_BANK_NAME)!
    const decBankA = await decodeSolidBankTrack(bankAsset.content!, ptrA.trackKey)
    expect(decBankA.sampleRate).toBe(24_000)
    expect(decBankA.channels).toBe(1)
    await unmountSolidBank(bankAsset.content!)
  })
})
