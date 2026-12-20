import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { pathToFileURL } from 'node:url'
import {
  buildSolidBankFromWavs,
  decodeQuaAudio,
  decodeSolidBankTrack,
  encodeDecodedToWav,
  encodePcmToQuaAudio,
} from '../dist/index.js'

function writeFloatOrInt16Wav(pcmF32, sampleRate, channels, int16 = true) {
  const frames = Math.floor(pcmF32.length / channels)
  if (int16) {
    const ints = new Int32Array(pcmF32.length)
    for (let i = 0; i < pcmF32.length; i++) {
      ints[i] = Math.round(Math.max(-1, Math.min(1, pcmF32[i])) * 32767)
    }
    return encodeDecodedToWav({
      sampleRate,
      channels,
      totalSamples: frames,
      durationSeconds: frames / sampleRate,
      mode: 'lossless',
      precision: 'int16',
      interleavedF32: pcmF32,
      channelData: [],
      exactPcmI32: ints,
    })
  }
  return encodeDecodedToWav({
    sampleRate,
    channels,
    totalSamples: frames,
    durationSeconds: frames / sampleRate,
    mode: 'lossy',
    precision: 'float32',
    interleavedF32: pcmF32,
    channelData: [],
  })
}

function ffmpegTranscodeAndDecode(wavPath, outPath, codecArgs) {
  execFileSync('ffmpeg', ['-y', '-v', 'error', '-i', wavPath, ...codecArgs, outPath], {
    maxBuffer: 64 * 1024 * 1024,
  })
  const encodedSize = readFileSync(outPath).byteLength
  const decodedRaw = execFileSync(
    'ffmpeg',
    [
      '-v',
      'error',
      '-i',
      outPath,
      '-f',
      'f32le',
      '-acodec',
      'pcm_f32le',
      '-ar',
      '48000',
      '-ac',
      '2',
      'pipe:1',
    ],
    { maxBuffer: 64 * 1024 * 1024 },
  )
  const floats = new Float32Array(
    decodedRaw.buffer,
    decodedRaw.byteOffset,
    Math.floor(decodedRaw.byteLength / 4),
  )
  return { encodedSize, pcmF32: new Float32Array(floats) }
}

// Compute DFT power in [fLo, fHi] Hz on a Hann-windowed 4096-sample segment for HF LSD & retention
function measureHighFreqAndSpatialMetrics(orig, test, sampleRate = 48000) {
  // Align codec group delay (-2048..+2048 samples) by maximizing Mid cross-correlation
  const searchRange = 1200
  let bestLag = 0
  let bestCorr = -Infinity
  const probeStart = 12000
  const probeLen = 8192
  for (let lag = -searchRange; lag <= searchRange; lag += 1) {
    let c = 0
    for (let i = 0; i < probeLen; i += 4) {
      const a = orig[(probeStart + i) * 2]
      const b = test[(probeStart + i + lag) * 2] ?? 0
      c += a * b
    }
    if (c > bestCorr) {
      bestCorr = c
      bestLag = lag
    }
  }

  // Compute 1024-point windowed power spectra across 16 blocks in [8192..orig/2-8192]
  const fftN = 1024
  const bins = fftN / 2
  const origBandPower = new Float64Array(bins)
  const testBandPower = new Float64Array(bins)
  const totalFrames = Math.floor(orig.length / 2)
  const numBlocks = 16
  const step = Math.floor((totalFrames - 16384) / numBlocks)

  // Precompute cosine/sine table for bins in 10kHz..22kHz (k = 213..469 for N=1024 @ 48kHz)
  const kLo = Math.floor((12000 / sampleRate) * fftN)
  const kHi = Math.floor((21500 / sampleRate) * fftN)

  for (let blk = 0; blk < numBlocks; blk++) {
    const start = 6000 + blk * step
    for (let k = kLo; k <= kHi; k++) {
      let reO = 0
      let imO = 0
      let reT = 0
      let imT = 0
      const wStep = (2 * Math.PI * k) / fftN
      for (let n = 0; n < fftN; n++) {
        const hann = 0.5 * (1 - Math.cos((2 * Math.PI * n) / (fftN - 1)))
        const oL = orig[(start + n) * 2] * hann
        const tIdx = (start + n + bestLag) * 2
        const tL = (test[tIdx] ?? 0) * hann
        const ang = wStep * n
        const cs = Math.cos(ang)
        const sn = Math.sin(ang)
        reO += oL * cs
        imO -= oL * sn
        reT += tL * cs
        imT -= tL * sn
      }
      origBandPower[k] += reO * reO + imO * imO
      testBandPower[k] += reT * reT + imT * imT
    }
  }

  let sumOrigHf = 0
  let sumTestHf = 0
  let lsdSqSum = 0
  let lsdCount = 0
  for (let k = kLo; k <= kHi; k++) {
    const pO = origBandPower[k] + 1e-9
    const pT = testBandPower[k] + 1e-9
    sumOrigHf += pO
    sumTestHf += pT
    const dbDiff = 10 * Math.log10(pT / pO)
    lsdSqSum += dbDiff * dbDiff
    lsdCount++
  }
  const hfRetentionDb = 10 * Math.log10(sumTestHf / sumOrigHf)
  const hfLsdDb = Math.sqrt(lsdSqSum / Math.max(1, lsdCount))

  // Spatial metrics: ILD (10*log10(E_L / E_R)) and Interaural Coherence IC = <L,R>/sqrt(E_L*E_R),
  // plus full-band aligned SNR!
  let oEL = 0, oER = 0, oLR = 0
  let tEL = 0, tER = 0, tLR = 0
  let errSq = 0
  for (let i = 8192; i < totalFrames - 8192; i++) {
    const oL = orig[i * 2]
    const oR = orig[i * 2 + 1]
    oEL += oL * oL
    oER += oR * oR
    oLR += oL * oR

    const ti = i + bestLag
    const tL = test[ti * 2] ?? 0
    const tR = test[ti * 2 + 1] ?? 0
    tEL += tL * tL
    tER += tR * tR
    tLR += tL * tR
    errSq += (oL - tL) * (oL - tL) + (oR - tR) * (oR - tR)
  }
  const origIldDb = 10 * Math.log10((oEL + 1e-12) / (oER + 1e-12))
  const testIldDb = 10 * Math.log10((tEL + 1e-12) / (tER + 1e-12))
  const origIc = oLR / Math.sqrt((oEL + 1e-12) * (oER + 1e-12))
  const testIc = tLR / Math.sqrt((tEL + 1e-12) * (tER + 1e-12))
  const snrDb = 10 * Math.log10((oEL + oER + 1e-12) / (errSq + 1e-12))

  return {
    snrDb,
    hfRetentionDb,
    hfLsdDb,
    ildErrorDb: Math.abs(testIldDb - origIldDb),
    icError: Math.abs(testIc - origIc),
  }
}

// Compare against a separately built revision on the same machine. Identical
// float bits imply the same input to every spectral and spatial metric below.
function checkPlayback(label, reference, actual) {
  for (const field of ['sampleRate', 'channels', 'precision', 'mode', 'totalSamples'])
    assert.equal(actual[field], reference[field], label + ' ' + field)
  for (const field of reference.mode === 'lossless' ? ['exactPcmI32', 'interleavedF32'] : ['interleavedF32']) {
    const bytes = a => Buffer.from(a.buffer, a.byteOffset, a.byteLength)
    assert.ok(bytes(reference[field]).equals(bytes(actual[field])), label + ' changed ' + field)
  }
}

async function main() {
  const compressionLevel = process.argv.includes('--high-compression') ? 'high' : 'standard'
  console.log('QuaAudio compression level', compressionLevel)
  const baselineArg = process.argv.find(arg => arg.startsWith('--baseline='))
  const baseline = baselineArg ? await import(pathToFileURL(baselineArg.slice('--baseline='.length)).href) : null
  async function encodeChecked(label, pcm, options) {
    const encoded = await encodePcmToQuaAudio(pcm, { ...options, compressionLevel })
    if (!baseline) return encoded
    const original = await baseline.encodePcmToQuaAudio(pcm, options)
    assert.ok(encoded.length <= original.length, label + ' grew')
    if (options.mode === 'lossy' && compressionLevel === 'standard') {
      // All VBR fixtures use int16 reference PCM.
      const raw = pcm.length * 2
      const target = options.targetRatio
      const byteError = size => Math.abs(size - raw / target)
      const ratioError = size => Math.abs(raw / size - target)
      assert.ok(byteError(encoded.length) <= byteError(original.length), label + ' byte error')
      assert.ok(ratioError(encoded.length) <= ratioError(original.length), label + ' ratio error')
    }
    const reference = await baseline.decodeQuaAudio(original)
    // Old decoders can only read files whose container version did not change
    // (lossless files moved to version 2; lossy files stay at version 1).
    if (encoded[4] === original[4])
      checkPlayback(label, reference, await baseline.decodeQuaAudio(encoded))
    checkPlayback(label, reference, await decodeQuaAudio(encoded))
    checkPlayback(label, reference, await decodeQuaAudio(original))
    return encoded
  }

  const dir = mkdtempSync(join(tmpdir(), 'quaaudio-bench-'))
  try {
    const sr = 48_000
    console.log('=== 1. Lossless & Blank-Elision Benchmark ===')

    // Case A: Galgame Dialogue Voice + Pauses (4s stereo 16-bit = 768,000 B)
    const voiceFrames = sr * 4
    const voicePcm = new Int16Array(voiceFrames * 2)
    for (const [sSec, eSec, f0] of [[0.45, 1.35, 205], [1.75, 2.60, 218], [3.00, 3.45, 195]]) {
      for (let i = Math.floor(sSec * sr); i < Math.floor(eSec * sr); i++) {
        const t = i / sr
        const env = Math.sin(Math.PI * ((i / sr - sSec) / (eSec - sSec)))
        let v = 0
        for (let h = 1; h <= 14; h++) {
          v += (Math.sin(2 * Math.PI * f0 * h * t) / h) * Math.exp(-0.12 * h)
        }
        const s = Math.round(v * env * 13000)
        voicePcm[i * 2] = s
        voicePcm[i * 2 + 1] = s
      }
    }
    const voiceWavPath = join(dir, 'voice.wav')
    const voiceFlacPath = join(dir, 'voice.flac')
    const voiceWav = writeFloatOrInt16Wav(Float32Array.from(voicePcm, x => x / 32768), sr, 2, true)
    writeFileSync(voiceWavPath, voiceWav)
    execFileSync('ffmpeg', ['-y', '-v', 'error', '-i', voiceWavPath, '-c:a', 'flac', '-compression_level', '8', voiceFlacPath])
    const voiceFlacSize = readFileSync(voiceFlacPath).byteLength
    const voiceQaa = await encodeChecked('voice', voicePcm, { sampleRate: sr, channels: 2, mode: 'lossless' })
    const voiceDec = await decodeQuaAudio(voiceQaa)
    let maxDiff = 0
    for (let i = 0; i < voicePcm.length; i++) {
      maxDiff = Math.max(maxDiff, Math.abs(voicePcm[i] - voiceDec.exactPcmI32[i]))
    }
    console.log(
      `Galgame Voice (4s 48kHz Stereo 16-bit): WAV ${voiceWav.byteLength} B | FLAC-8 ${voiceFlacSize} B (${(voiceWav.byteLength / voiceFlacSize).toFixed(2)}x) | QuaAudio Lossless ${voiceQaa.byteLength} B (${(voiceWav.byteLength / voiceQaa.byteLength).toFixed(2)}x) | maxAbsDiff=${maxDiff}`,
    )

    // Case B: 12-Track Solid Bank (.qaab) vs Separate .qaa
    const bankInputs = []
    let separateSum = 0
    let rawWavSum = 0
    for (let idx = 0; idx < 12; idx++) {
      const clipLen = sr // 1s
      const clip = new Int16Array(clipLen * 2)
      for (let i = 6000; i < clipLen - 8000; i++) {
        const t = i / sr
        const f0 = 220 + (idx % 4) * 5
        const val = Math.round(
          Math.sin(2 * Math.PI * f0 * t) * 10000
          + Math.sin(4 * Math.PI * f0 * t) * 5000
          + Math.cos(6 * Math.PI * f0 * t) * 2500,
        )
        clip[i * 2] = val
        clip[i * 2 + 1] = val
      }
      const single = await encodeChecked('clip ' + idx, clip, { sampleRate: sr, channels: 2, mode: 'lossless' })
      separateSum += single.byteLength
      const wavBytes = writeFloatOrInt16Wav(Float32Array.from(clip, x => x / 32768), sr, 2, true)
      rawWavSum += wavBytes.byteLength
      bankInputs.push({ key: `voice/scene_${idx}_char_${idx % 4}.wav`, wavBytes, mode: 'lossless' })
    }
    const solidBank = await buildSolidBankFromWavs(bankInputs, undefined, compressionLevel)
    if (baseline) {
      const original = await baseline.buildSolidBankFromWavs(bankInputs)
      assert.ok(solidBank.length <= original.length, 'bank grew')
      for (const { key } of bankInputs) {
        const reference = await baseline.decodeSolidBankTrack(original, key)
        if (solidBank[4] === original[4])
          checkPlayback(key, reference, await baseline.decodeSolidBankTrack(solidBank, key))
        checkPlayback(key, reference, await decodeSolidBankTrack(solidBank, key))
        checkPlayback(key, reference, await decodeSolidBankTrack(original, key))
      }
    }
    const sampleTrack = await decodeSolidBankTrack(solidBank, 'voice/scene_0_char_0.wav')
    console.log(
      `12-Clip Solid Bank: Raw WAV ${rawWavSum} B -> Separate QAA ${separateSum} B (${(rawWavSum / separateSum).toFixed(2)}x) -> Solid QAAB ${solidBank.byteLength} B (${(rawWavSum / solidBank.byteLength).toFixed(2)}x, -${(((separateSum - solidBank.byteLength) / separateSum) * 100).toFixed(1)}% extra solid savings, decoded frames=${sampleTrack.totalSamples})`,
    )

    console.log('\n=== 2. Perceptual Spatial VBR vs MP3 & Ogg Vorbis (48 kHz Stereo Master) ===')
    // 3s rich stereo master with 12-21 kHz shimmer, harmonic chords, transients, pan & diffuse room IC
    const masterFrames = sr * 3
    const masterF32 = new Float32Array(masterFrames * 2)
    let rng = 0x9E3779B9
    for (let i = 0; i < masterFrames; i++) {
      const t = i / sr
      rng ^= rng << 13
      rng ^= rng >>> 17
      rng ^= rng << 5
      const n1 = ((rng | 0) / 2147483648)
      rng ^= rng << 13
      rng ^= rng >>> 17
      rng ^= rng << 5
      const n2 = ((rng | 0) / 2147483648)

      // Musical chord + percussive attacks every 0.5s
      const beatPhase = (t % 0.5)
      const transient = beatPhase < 0.018 ? Math.exp(-beatPhase * 220) * n1 * 0.45 : 0
      const chord = 0.28 * Math.sin(2 * Math.PI * 261.63 * t)
        + 0.20 * Math.sin(2 * Math.PI * 329.63 * t)
        + 0.16 * Math.sin(2 * Math.PI * 392.00 * t)
        + 0.10 * Math.sin(2 * Math.PI * 784.00 * t)

      // High-frequency harmonic shimmer & airy overtones (13.5 kHz, 16.8 kHz, 19.6 kHz)
      const hfShimmer = 0.09 * Math.sin(2 * Math.PI * 13_500 * t)
        + 0.075 * Math.sin(2 * Math.PI * 16_800 * t)
        + 0.06 * Math.cos(2 * Math.PI * 19_600 * t)
        + 0.025 * (n1 - n2)

      // Wide decorrelated stereo ambience
      const diffuseSide = 0.12 * Math.sin(2 * Math.PI * 4200 * t + 1.2) + 0.03 * n2

      masterF32[i * 2] = Math.max(-0.98, Math.min(0.98, 0.82 * (chord + hfShimmer + transient) + diffuseSide))
      masterF32[i * 2 + 1] = Math.max(-0.98, Math.min(0.98, 0.48 * (chord + hfShimmer + transient) - diffuseSide))
    }

    const masterWavBytes = writeFloatOrInt16Wav(masterF32, sr, 2, true)
    const masterWavPath = join(dir, 'master.wav')
    writeFileSync(masterWavPath, masterWavBytes)
    const rawPcmBytes = masterFrames * 2 * 2

    for (const targetRatio of [12, 16, 24]) {
      const qaaBytes = await encodeChecked('VBR ' + targetRatio, masterF32, {
        sampleRate: sr,
        channels: 2,
        mode: 'lossy',
        targetRatio,
        precision: 'int16',
      })
      const qaaDec = await decodeQuaAudio(qaaBytes)
      const eqKbps = Math.max(32, Math.round((qaaBytes.byteLength * 8) / 3 / 1000))

      const mp3Res = ffmpegTranscodeAndDecode(masterWavPath, join(dir, `m_${targetRatio}.mp3`), [
        '-c:a',
        'libmp3lame',
        '-b:a',
        `${eqKbps}k`,
      ])
      const oggRes = ffmpegTranscodeAndDecode(masterWavPath, join(dir, `o_${targetRatio}.ogg`), [
        '-c:a',
        'vorbis',
        '-strict',
        '-2',
        '-b:a',
        `${eqKbps}k`,
      ])
      const opusRes = ffmpegTranscodeAndDecode(masterWavPath, join(dir, `op_${targetRatio}.ogg`), [
        '-c:a',
        'libopus',
        '-b:a',
        `${eqKbps}k`,
      ])

      const mQaa = measureHighFreqAndSpatialMetrics(masterF32, qaaDec.interleavedF32, sr)
      const mMp3 = measureHighFreqAndSpatialMetrics(masterF32, mp3Res.pcmF32, sr)
      const mOgg = measureHighFreqAndSpatialMetrics(masterF32, oggRes.pcmF32, sr)
      const mOpus = measureHighFreqAndSpatialMetrics(masterF32, opusRes.pcmF32, sr)

      console.log(`\n--- Target Ratio ${targetRatio}:1 (~${eqKbps} kbps equivalent) ---`)
      console.log(
        `  QuaAudio VBR : ${(rawPcmBytes / qaaBytes.byteLength).toFixed(2)}x (${qaaBytes.byteLength} B) | SNR: +${mQaa.snrDb.toFixed(2)} dB | 12-21.5kHz Retention: ${mQaa.hfRetentionDb >= 0 ? '+' : ''}${mQaa.hfRetentionDb.toFixed(2)} dB | HF LSD: ${mQaa.hfLsdDb.toFixed(2)} dB | ILD err: ${mQaa.ildErrorDb.toFixed(2)} dB | IC err: ${mQaa.icError.toFixed(3)}`,
      )
      console.log(
        `  MP3 (LAME)   : ${(rawPcmBytes / mp3Res.encodedSize).toFixed(2)}x (${mp3Res.encodedSize} B) | SNR: +${mMp3.snrDb.toFixed(2)} dB | 12-21.5kHz Retention: ${mMp3.hfRetentionDb >= 0 ? '+' : ''}${mMp3.hfRetentionDb.toFixed(2)} dB | HF LSD: ${mMp3.hfLsdDb.toFixed(2)} dB | ILD err: ${mMp3.ildErrorDb.toFixed(2)} dB | IC err: ${mMp3.icError.toFixed(3)}`,
      )
      console.log(
        `  Ogg (Vorbis) : ${(rawPcmBytes / oggRes.encodedSize).toFixed(2)}x (${oggRes.encodedSize} B) | SNR: +${mOgg.snrDb.toFixed(2)} dB | 12-21.5kHz Retention: ${mOgg.hfRetentionDb >= 0 ? '+' : ''}${mOgg.hfRetentionDb.toFixed(2)} dB | HF LSD: ${mOgg.hfLsdDb.toFixed(2)} dB | ILD err: ${mOgg.ildErrorDb.toFixed(2)} dB | IC err: ${mOgg.icError.toFixed(3)}`,
      )
      console.log(
        `  Ogg (Opus)   : ${(rawPcmBytes / opusRes.encodedSize).toFixed(2)}x (${opusRes.encodedSize} B) | SNR: +${mOpus.snrDb.toFixed(2)} dB | 12-21.5kHz Retention: ${mOpus.hfRetentionDb >= 0 ? '+' : ''}${mOpus.hfRetentionDb.toFixed(2)} dB | HF LSD: ${mOpus.hfLsdDb.toFixed(2)} dB | ILD err: ${mOpus.ildErrorDb.toFixed(2)} dB | IC err: ${mOpus.icError.toFixed(3)}`,
      )
    }
    if (baseline)
      console.log('Baseline size, PCM and cross-version playback checks passed for ' + compressionLevel)
  }
  finally {
    rmSync(dir, { recursive: true, force: true })
  }
}

main().catch((err) => {
  console.error(err)
  process.exit(1)
})
