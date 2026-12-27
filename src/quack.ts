import type { QuaAudioEncodeOptions, QuaAudioMode, QuaAudioSamplePrecision } from './index.js'
import { spawn } from 'node:child_process'
import { createHash } from 'node:crypto'
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { dirname, extname, join } from 'node:path'
import {
  buildSolidBankFromWavs,
  createQuaAudioPointer,
  decodeQuaAudio,
  encodeDecodedToWav,
  encodeWavToQuaAudio,
  inspectQuaAudio,
  isQuaAudio,
  isQuaAudioPointer,
  QAA_MIME_TYPE,
  QAAB_MIME_TYPE,
  QAAR_MIME_TYPE,
  resamplePcm,
  resampleWavBytes,
} from './index.js'

export { QAA_MIME_TYPE, QAAB_MIME_TYPE, QAAR_MIME_TYPE }
export const QUA_AUDIO_SOLID_BANK_NAME = '__quaaudio__/solid.qaab'
export const QUA_AUDIO_SOLID_BANK_RELATIVE_PATH = `data/${QUA_AUDIO_SOLID_BANK_NAME}`

export interface QuackAudioMetadataLike {
  duration: number
  format: string
  bitrate?: number
  sampleRate?: number
  channels?: number
}

export interface QuackAssetLike {
  name: string
  path: string
  relativePath: string
  size: number
  hash: string
  type: string
  locales: string[]
  mimeType?: string
  mtime?: number
  version?: number
  mediaMetadata?: QuackAudioMetadataLike | Record<string, any>
  content?: Uint8Array | Buffer
  pipeline?: Record<string, any>
}

export interface QuackAssetContextLike {
  asset: QuackAssetLike
  buffer: Buffer
  metadata: Record<string, any>
}

export interface QuaAudioQuackOptions extends QuaAudioEncodeOptions {
  /**
   * Enable QuaAudio processing. Defaults to `true`.
   */
  enabled?: boolean
  /**
   * Pack short/medium audio assets into sharded cross-track solid `.qaab` banks
   * (`data/__quaaudio__/solid.qaab`...) with 48-byte `QAAR` pointers at original logical paths.
   * Defaults to `true`.
   */
  solidBank?: boolean
  /**
   * Maximum uncompressed structured bytes per solid chunk in `.qaab` (defaults to 512 KiB).
   */
  solidChunkBudgetBytes?: number
  /**
   * Tracks whose duration is >= `streamThresholdSeconds` (defaults to `15` seconds) are encoded as
   * standalone cluster-seekable `.qaa` payloads instead of entering `.qaab`, avoiding I/O & memory
   * spikes during long BGM streaming. Set `0` or `Infinity` to force all tracks into `.qaab`.
   */
  streamThresholdSeconds?: number
  /**
   * Maximum raw uncompressed PCM bytes packed into each `.qaab` shard before starting a new shard
   * (defaults to 8 MiB raw PCM, typically ~500 KiB–1.2 MiB compressed on disk per shard).
   */
  maxBankRawBytes?: number
  /**
   * When `true` (used by implicit default bundling), leave non-decodable mock/placeholder audio buffers
   * untouched rather than aborting the build. Defaults to `false`.
   */
  allowPassthroughOnDecodeError?: boolean
  /**
   * Rewrite asset extension to `.qaa` when `solidBank` is disabled.
   * Defaults to `false` so existing `@PlayBGM('audio/bgm/ch01.ogg')` references work unchanged!
   */
  rewriteExtension?: boolean
  /**
   * Optional source-relative directory/file prefixes to include.
   */
  paths?: string[]
  /**
   * Optional target output sample rate in Hz (`1..768000`). Alias for `targetSampleRate`.
   * Resamples via QuaAudio's cleanroom Kaiser-windowed sinc resampler before encoding.
   */
  sampleRate?: number
  /**
   * Optional target output channel count (`1..8`). Alias for `targetChannels`.
   */
  channels?: number
  /**
   * Path to `ffmpeg` executable used when decoding `.ogg`/`.mp3`/`.flac`/`.m4a` sources to lossless WAV PCM.
   * Defaults to `'ffmpeg'`.
   */
  ffmpegBinary?: string
}

export function formatSolidBankShardName(shardIndex: number): string {
  return shardIndex === 0
    ? QUA_AUDIO_SOLID_BANK_NAME
    : `__quaaudio__/solid.${String(shardIndex).padStart(4, '0')}.qaab`
}

const AUDIO_EXTS = new Set(['.wav', '.ogg', '.opus', '.mp3', '.flac', '.aac', '.m4a', '.qaa'])

function isWavBuffer(bytes: Uint8Array): boolean {
  return bytes.byteLength >= 12
    && bytes[0] === 0x52 // R
    && bytes[1] === 0x49 // I
    && bytes[2] === 0x46 // F
    && bytes[3] === 0x46 // F
    && bytes[8] === 0x57 // W
    && bytes[9] === 0x41 // A
    && bytes[10] === 0x56 // V
    && bytes[11] === 0x45 // E
}

function sha256Hex(bytes: Uint8Array): string {
  return createHash('sha256').update(bytes).digest('hex')
}

function parseWavQuickMeta(wavBytes: Uint8Array): {
  sampleRate: number
  channels: number
  totalSamples: number
  precision: QuaAudioSamplePrecision
} {
  const view = new DataView(wavBytes.buffer, wavBytes.byteOffset, wavBytes.byteLength)
  let pos = 12
  let fmtTag = 1
  let channels = 1
  let sampleRate = 48000
  let bitsPerSample = 16
  let dataBytes = 0

  while (pos + 8 <= wavBytes.byteLength) {
    const id = String.fromCharCode(
      wavBytes[pos]!,
      wavBytes[pos + 1]!,
      wavBytes[pos + 2]!,
      wavBytes[pos + 3]!,
    )
    const size = view.getUint32(pos + 4, true)
    pos += 8
    if (id === 'fmt ' && size >= 16) {
      fmtTag = view.getUint16(pos, true)
      channels = view.getUint16(pos + 2, true)
      sampleRate = view.getUint32(pos + 4, true)
      bitsPerSample = view.getUint16(pos + 14, true)
      if (fmtTag === 0xFFFE && size >= 40) {
        fmtTag = view.getUint16(pos + 24, true)
      }
    }
    else if (id === 'data') {
      dataBytes = Math.min(size, wavBytes.byteLength - pos)
      break
    }
    pos += size + (size & 1)
  }

  const bytesPerSample = Math.max(1, bitsPerSample >> 3)
  const totalSamples = Math.floor(dataBytes / Math.max(1, channels * bytesPerSample))
  const precision: QuaAudioSamplePrecision = fmtTag === 3
    ? 'float32'
    : bitsPerSample <= 8
      ? 'int8'
      : bitsPerSample <= 16
        ? 'int16'
        : bitsPerSample <= 24 ? 'int24' : 'int32'

  return { sampleRate, channels, totalSamples, precision }
}

/**
 * Decode a standard PCM/IEEE-Float RIFF/WAVE buffer (8/16/24/32-bit int or 32-bit float) into
 * interleaved `Float32Array` samples, optionally resampling and/or remixing via QuaAudio's
 * cleanroom Kaiser-windowed sinc resampler. Returns `null` if the WAV uses a non-PCM compression tag.
 */
export async function decodeWavBytesToFloat32Pcm(
  wavBytes: Uint8Array,
  options: { targetSampleRate?: number, targetChannels?: number } = {},
): Promise<{ samples: Float32Array, sampleRate: number, channels: number } | null> {
  if (!isWavBuffer(wavBytes)) {
    return null
  }
  const view = new DataView(wavBytes.buffer, wavBytes.byteOffset, wavBytes.byteLength)
  let pos = 12
  let fmtTag = 0
  let channels = 0
  let sampleRate = 0
  let bitsPerSample = 0
  let dataOffset = -1
  let dataBytes = 0

  while (pos + 8 <= wavBytes.byteLength) {
    const id = String.fromCharCode(
      wavBytes[pos]!,
      wavBytes[pos + 1]!,
      wavBytes[pos + 2]!,
      wavBytes[pos + 3]!,
    )
    const size = view.getUint32(pos + 4, true)
    pos += 8
    if (id === 'fmt ' && size >= 16) {
      fmtTag = view.getUint16(pos, true)
      channels = view.getUint16(pos + 2, true)
      sampleRate = view.getUint32(pos + 4, true)
      bitsPerSample = view.getUint16(pos + 14, true)
      if (fmtTag === 0xFFFE && size >= 40) {
        fmtTag = view.getUint16(pos + 24, true)
      }
    }
    else if (id === 'data') {
      dataOffset = pos
      dataBytes = Math.min(size, wavBytes.byteLength - pos)
      break
    }
    pos += size + (size & 1)
  }

  if (
    dataOffset < 0
    || channels < 1
    || channels > 8
    || sampleRate < 1
    || sampleRate > 768_000
    || !(
      (fmtTag === 1 && (bitsPerSample === 8 || bitsPerSample === 16 || bitsPerSample === 24 || bitsPerSample === 32))
      || (fmtTag === 3 && bitsPerSample === 32)
    )
  ) {
    return null
  }

  const bytesPerSample = bitsPerSample >> 3
  const frameSize = channels * bytesPerSample
  const frames = Math.floor(dataBytes / frameSize)
  const totalValues = frames * channels
  const raw = new Float32Array(totalValues)
  let p = dataOffset

  if (fmtTag === 3 && bitsPerSample === 32) {
    for (let i = 0; i < totalValues; i++, p += 4) {
      const v = view.getFloat32(p, true)
      raw[i] = Number.isFinite(v) ? v : 0
    }
  }
  else if (bitsPerSample === 16) {
    for (let i = 0; i < totalValues; i++, p += 2) {
      raw[i] = view.getInt16(p, true) / 32768
    }
  }
  else if (bitsPerSample === 24) {
    for (let i = 0; i < totalValues; i++, p += 3) {
      const u = wavBytes[p]! | (wavBytes[p + 1]! << 8) | (wavBytes[p + 2]! << 16)
      const s = (u << 8) >> 8
      raw[i] = s / 8388608
    }
  }
  else if (bitsPerSample === 32) {
    for (let i = 0; i < totalValues; i++, p += 4) {
      raw[i] = view.getInt32(p, true) / 2147483648
    }
  }
  else {
    for (let i = 0; i < totalValues; i++, p += 1) {
      raw[i] = (wavBytes[p]! - 128) / 128
    }
  }

  const dstRate = options.targetSampleRate ?? sampleRate
  const dstChannels = options.targetChannels ?? channels
  if (dstRate === sampleRate && dstChannels === channels) {
    return { samples: raw, sampleRate, channels }
  }

  const resampled = await resamplePcm(raw, {
    sampleRate,
    targetSampleRate: dstRate,
    channels,
    targetChannels: dstChannels,
  })
  return {
    samples: resampled.pcm,
    sampleRate: resampled.sampleRate,
    channels: resampled.channels,
  }
}

/**
 * Convert any supported audio file buffer (`WAV`, `QAA`, `OGG`, `MP3`, `FLAC`, `AAC`, `M4A`)
 * into a lossless 24-bit/16-bit RIFF/WAVE PCM buffer for cleanroom QuaAudio encoding.
 */
export async function decodeSourceAudioToWavBytes(
  buffer: Uint8Array,
  extensionHint = '.audio',
  ffmpegBinary = 'ffmpeg',
): Promise<Uint8Array> {
  if (isWavBuffer(buffer)) {
    return buffer
  }
  if (isQuaAudio(buffer)) {
    const dec = await decodeQuaAudio(buffer)
    return encodeDecodedToWav(dec)
  }

  // Try zero-disk pipe via ffmpeg first; fall back to temp file for seek-dependent containers (e.g. .m4a)
  try {
    return await runFfmpegPipeToWav(buffer, ffmpegBinary)
  }
  catch {
    const dir = await mkdtemp(join(tmpdir(), 'quaaudio-src-'))
    const inFile = join(dir, `input${extensionHint || '.audio'}`)
    const outFile = join(dir, 'output.wav')
    try {
      await writeFile(inFile, buffer)
      await runFfmpegFileToWav(inFile, outFile, ffmpegBinary)
      return new Uint8Array(await readFile(outFile))
    }
    finally {
      await rm(dir, { recursive: true, force: true })
    }
  }
}

function runFfmpegPipeToWav(input: Uint8Array, ffmpegBinary: string): Promise<Uint8Array> {
  return new Promise((resolve, reject) => {
    const child = spawn(
      ffmpegBinary,
      ['-v', 'error', '-i', 'pipe:0', '-vn', '-c:a', 'pcm_s24le', '-f', 'wav', 'pipe:1'],
      { stdio: ['pipe', 'pipe', 'pipe'] },
    )
    const chunks: Buffer[] = []
    let stderr = ''
    child.stdout.on('data', (chunk: Buffer) => chunks.push(chunk))
    child.stderr.on('data', (chunk: Buffer) => {
      stderr += chunk.toString('utf8')
    })
    child.once('error', reject)
    child.once('close', (code) => {
      if (code === 0 && chunks.length > 0) {
        const merged = Buffer.concat(chunks)
        resolve(new Uint8Array(merged.buffer, merged.byteOffset, merged.byteLength))
      }
      else {
        reject(new Error(`ffmpeg pipe decode failed (${code}): ${stderr.trim()}`))
      }
    })
    child.stdin.on('error', () => {})
    child.stdin.end(Buffer.from(input.buffer, input.byteOffset, input.byteLength))
  })
}

function runFfmpegFileToWav(inPath: string, outPath: string, ffmpegBinary: string): Promise<void> {
  return new Promise((resolve, reject) => {
    const child = spawn(
      ffmpegBinary,
      ['-y', '-v', 'error', '-i', inPath, '-vn', '-c:a', 'pcm_s24le', '-f', 'wav', outPath],
      { stdio: ['ignore', 'ignore', 'pipe'] },
    )
    let stderr = ''
    child.stderr.on('data', (chunk: Buffer) => {
      stderr += chunk.toString('utf8')
    })
    child.once('error', reject)
    child.once('close', (code) => {
      if (code === 0) {
        resolve()
      }
      else {
        reject(new Error(`ffmpeg decode failed (${code}): ${stderr.trim()}`))
      }
    })
  })
}

/**
 * Transcode an arbitrary audio buffer (`WAV`, `OGG`, `MP3`, `FLAC`, `AAC`, `M4A`, `QAA`)
 * into a single-track `.qaa` buffer (defaults to spectral `'lossless'` + solid clusters).
 */
export async function transcodeAudioBufferToQaa(
  input: Uint8Array,
  options: QuaAudioQuackOptions & { extensionHint?: string } = {},
): Promise<{ buffer: Buffer, info: ReturnType<typeof inspectQuaAudio> }> {
  const mode: QuaAudioMode = options.mode ?? 'lossless'
  const targetRatio = options.targetRatio ?? 8.0
  const quality = options.quality
  const solid = options.solid !== false
  const targetSampleRate = options.targetSampleRate ?? options.sampleRate
  const targetChannels = options.targetChannels ?? options.channels

  if (isQuaAudio(input)) {
    const existing = inspectQuaAudio(input)
    if (
      existing.mode === mode
      && existing.solidClusters === solid
      && (targetSampleRate === undefined || existing.sampleRate === targetSampleRate)
      && (targetChannels === undefined || existing.channels === targetChannels)
      && (mode === 'lossless' || (quality === undefined && Math.abs((existing.targetRatio ?? 8) - targetRatio) < 0.05))
    ) {
      const buf = Buffer.from(input.buffer, input.byteOffset, input.byteLength)
      return { buffer: buf, info: existing }
    }
  }

  const wavBytes = await decodeSourceAudioToWavBytes(
    input,
    options.extensionHint,
    options.ffmpegBinary ?? 'ffmpeg',
  )
  const qaaBytes = await encodeWavToQuaAudio(wavBytes, {
    mode,
    targetRatio,
    quality,
    compressionLevel: options.compressionLevel,
    solid,
    targetSampleRate,
    targetChannels,
  })
  const info = inspectQuaAudio(qaaBytes)
  return {
    buffer: Buffer.from(qaaBytes.buffer, qaaBytes.byteOffset, qaaBytes.byteLength),
    info,
  }
}

/**
 * Pack matching `audio` assets in a Quack bundle using latency-aware QuaAudio strategies:
 * - Long tracks (`>= streamThresholdSeconds`, default 15s, e.g. BGM) are encoded as standalone
 *   seekable `.qaa` payloads (`QAA_MIME_TYPE`) for O(1)-memory cluster streaming.
 * - Short/medium clips (`< 15s`, e.g. voice lines & SFX) are grouped by locale/directory and
 *   packed into size-bounded Cross-Track Solid Bank shards (`data/__quaaudio__/solid.qaab`,
 *   `solid.0001.qaab`, ...), replaced at their logical paths by 48-byte `QAAR` pointers.
 */
export async function packAudioAssetsIntoSolidBank<T extends QuackAssetLike>(
  assets: readonly T[],
  options: QuaAudioQuackOptions = {},
): Promise<T[]> {
  if (options.enabled === false) {
    return [...assets]
  }
  const mode: QuaAudioMode = options.mode ?? 'lossless'
  const targetRatio = options.targetRatio ?? 8.0
  const quality = options.quality
  const filterPaths = options.paths
  const solid = options.solid !== false
  const chunkBudget = options.solidChunkBudgetBytes ?? 512 * 1024
  const streamThresholdSeconds = options.streamThresholdSeconds ?? 15
  const maxBankRawBytes = options.maxBankRawBytes ?? 8 * 1024 * 1024
  const allowPassthrough = options.allowPassthroughOnDecodeError === true
  const targetSampleRate = options.targetSampleRate ?? options.sampleRate
  const targetChannels = options.targetChannels ?? options.channels

  const audioIndices: number[] = []
  for (let i = 0; i < assets.length; i++) {
    const asset = assets[i]!
    if (asset.type !== 'audio') {
      continue
    }
    if (asset.content && isQuaAudioPointer(asset.content)) {
      continue
    }
    if (
      filterPaths?.length
      && !filterPaths.some(p => asset.relativePath === p || asset.relativePath.startsWith(`${p}/`))
    ) {
      continue
    }
    audioIndices.push(i)
  }

  if (audioIndices.length === 0) {
    return [...assets]
  }

  interface PreparedAudioItem {
    assetIndex: number
    localePrefix: string
    relativePath: string
    trackKey: string
    wavBytes: Uint8Array
    meta: ReturnType<typeof parseWavQuickMeta>
    duration: number
    rawPcmBytes: number
    originalSize: number
  }

  const standaloneItems: PreparedAudioItem[] = []
  const bankItems: PreparedAudioItem[] = []

  for (const idx of audioIndices) {
    const asset = assets[idx]!
    const rawBytes = asset.content
      ? new Uint8Array(asset.content.buffer, asset.content.byteOffset, asset.content.byteLength)
      : new Uint8Array(await readFile(asset.path))

    let wavBytes: Uint8Array
    try {
      wavBytes = await decodeSourceAudioToWavBytes(
        rawBytes,
        extname(asset.name) || '.audio',
        options.ffmpegBinary ?? 'ffmpeg',
      )
    }
    catch (err) {
      if (allowPassthrough) {
        continue
      }
      throw err
    }

    let meta = parseWavQuickMeta(wavBytes)
    if (
      (targetSampleRate !== undefined && meta.sampleRate !== targetSampleRate)
      || (targetChannels !== undefined && meta.channels !== targetChannels)
    ) {
      wavBytes = await resampleWavBytes(wavBytes, {
        sampleRate: targetSampleRate,
        channels: targetChannels,
      })
      meta = parseWavQuickMeta(wavBytes)
    }
    const duration = meta.sampleRate > 0 ? meta.totalSamples / meta.sampleRate : 0
    const bytesPerSample = meta.precision === 'int8' ? 1 : meta.precision === 'int16' ? 2 : meta.precision === 'int24' ? 3 : 4
    const rawPcmBytes = meta.totalSamples * meta.channels * bytesPerSample
    const localePrefix = asset.locales?.[0] || 'default'
    const trackKey = `${localePrefix}:${asset.relativePath}`
    const item: PreparedAudioItem = {
      assetIndex: idx,
      localePrefix,
      relativePath: asset.relativePath,
      trackKey,
      wavBytes,
      meta,
      duration,
      rawPcmBytes,
      originalSize: rawBytes.byteLength,
    }

    if (
      options.solidBank === false
      || (Number.isFinite(streamThresholdSeconds) && streamThresholdSeconds > 0 && duration >= streamThresholdSeconds)
    ) {
      standaloneItems.push(item)
    }
    else {
      bankItems.push(item)
    }
  }

  if (standaloneItems.length === 0 && bankItems.length === 0) {
    return [...assets]
  }

  const result: T[] = assets.map(a => ({ ...a }))

  // 1. Standalone cluster-streamed `.qaa` tracks (e.g. BGM >= 15s)
  for (const item of standaloneItems) {
    const qaaBytes = await encodeWavToQuaAudio(item.wavBytes, {
      mode,
      targetRatio,
      quality,
      compressionLevel: options.compressionLevel,
      solid,
    })
    const qaaBuffer = Buffer.from(qaaBytes.buffer, qaaBytes.byteOffset, qaaBytes.byteLength)
    const asset = result[item.assetIndex]!
    asset.content = qaaBuffer
    asset.size = qaaBuffer.length
    asset.hash = sha256Hex(qaaBuffer)
    asset.mimeType = QAA_MIME_TYPE
    asset.mediaMetadata = {
      ...(asset.mediaMetadata || {}),
      duration: item.duration,
      sampleRate: item.meta.sampleRate,
      channels: item.meta.channels,
      format: 'QAA',
    }
    asset.pipeline = {
      kind: 'audio',
      targetFormat: 'qaa',
      targetMimeType: QAA_MIME_TYPE,
      tool: 'quaaudio',
      originalSize: item.originalSize,
      outputSize: qaaBuffer.length,
      savedBytes: item.originalSize - qaaBuffer.length,
    }
  }

  if (bankItems.length === 0) {
    return result
  }

  // 2. Partition short/medium clips by (locale, directory, path) into size-bounded `.qaab` shards
  bankItems.sort((a, b) =>
    a.localePrefix.localeCompare(b.localePrefix)
    || dirname(a.relativePath).localeCompare(dirname(b.relativePath))
    || a.relativePath.localeCompare(b.relativePath),
  )

  const shards: PreparedAudioItem[][] = []
  let currentShard: PreparedAudioItem[] = []
  let currentShardRawBytes = 0
  for (const item of bankItems) {
    if (
      currentShard.length > 0
      && Number.isFinite(maxBankRawBytes)
      && maxBankRawBytes > 0
      && currentShardRawBytes + item.rawPcmBytes > maxBankRawBytes
    ) {
      shards.push(currentShard)
      currentShard = []
      currentShardRawBytes = 0
    }
    currentShard.push(item)
    currentShardRawBytes += item.rawPcmBytes
  }
  if (currentShard.length > 0) {
    shards.push(currentShard)
  }

  for (let shardIdx = 0; shardIdx < shards.length; shardIdx++) {
    const shardItems = shards[shardIdx]!
    const shardName = formatSolidBankShardName(shardIdx)
    const shardRelativePath = `data/${shardName}`
    const bankBytes = await buildSolidBankFromWavs(
      shardItems.map(item => ({
        key: item.trackKey,
        wavBytes: item.wavBytes,
        mode,
        targetRatio,
        quality,
      })),
      chunkBudget,
      options.compressionLevel,
    )

    for (const item of shardItems) {
      const asset = result[item.assetIndex]!
      const pointerBytes = createQuaAudioPointer({
        bankPath: shardRelativePath,
        trackKey: item.trackKey,
        sampleRate: item.meta.sampleRate,
        channels: item.meta.channels,
        precision: item.meta.precision,
        totalSamples: item.meta.totalSamples,
      })
      const pointerBuffer = Buffer.from(pointerBytes.buffer, pointerBytes.byteOffset, pointerBytes.byteLength)

      asset.content = pointerBuffer
      asset.size = pointerBuffer.length
      asset.hash = sha256Hex(pointerBuffer)
      asset.mimeType = QAAR_MIME_TYPE
      asset.mediaMetadata = {
        ...(asset.mediaMetadata || {}),
        duration: item.duration,
        sampleRate: item.meta.sampleRate,
        channels: item.meta.channels,
        format: 'QAA',
      }
      asset.pipeline = {
        kind: 'audio',
        targetFormat: 'qaa-solid',
        targetMimeType: QAAR_MIME_TYPE,
        tool: 'quaaudio',
        originalSize: item.originalSize,
        outputSize: pointerBuffer.length,
        savedBytes: item.originalSize - pointerBuffer.length,
      }
    }

    const bankBuffer = Buffer.from(bankBytes.buffer, bankBytes.byteOffset, bankBytes.byteLength)
    const bankAsset: QuackAssetLike = {
      type: 'data',
      name: shardName,
      path: shardRelativePath,
      relativePath: shardRelativePath,
      locales: ['default'],
      version: 1,
      mtime: Date.now(),
      content: bankBuffer,
      size: bankBuffer.length,
      hash: sha256Hex(bankBuffer),
      mimeType: QAAB_MIME_TYPE,
    }
    result.push(bankAsset as T)
  }

  return result
}

function replaceExt(p: string, nextExt: string): string {
  const cur = extname(p)
  return cur ? `${p.slice(0, -cur.length)}${nextExt}` : `${p}${nextExt}`
}

/**
 * Ordinary Quack asset-bundling plugin for per-asset `.qaa` encoding (`lossless` by default, or `lossy` VBR).
 * Compatible with `QuackConfig.plugins` without introducing any target-core adapter dependencies.
 */
export class QuaAudioPlugin {
  name = 'qua-audio'
  version = '0.1.0'
  private readonly options: QuaAudioQuackOptions

  constructor(options: QuaAudioQuackOptions = {}) {
    this.options = options
  }

  async processAsset(context: QuackAssetContextLike): Promise<void> {
    if (this.options.enabled === false) {
      return
    }
    if (context.asset.type !== 'audio') {
      return
    }
    const ext = extname(context.asset.name).toLowerCase()
    if (!context.asset.mimeType?.startsWith('audio/') && !AUDIO_EXTS.has(ext)) {
      return
    }
    if (isQuaAudioPointer(context.buffer)) {
      return
    }

    const originalSize = context.buffer.length
    const { buffer, info } = await transcodeAudioBufferToQaa(context.buffer, {
      ...this.options,
      extensionHint: ext || '.audio',
    })

    context.buffer = buffer
    context.asset.content = buffer
    context.asset.size = buffer.length
    context.asset.hash = sha256Hex(buffer)
    context.asset.mimeType = QAA_MIME_TYPE
    context.asset.mediaMetadata = {
      ...(context.asset.mediaMetadata || {}),
      duration: info.durationSeconds,
      sampleRate: info.sampleRate,
      channels: info.channels,
      format: 'QAA',
    }

    if (this.options.rewriteExtension) {
      context.asset.relativePath = replaceExt(context.asset.relativePath, '.qaa')
      context.asset.path = replaceExt(context.asset.path, '.qaa')
      context.asset.name = replaceExt(context.asset.name, '.qaa')
    }

    const pipelineResult = {
      kind: 'audio',
      targetFormat: 'qaa',
      targetMimeType: QAA_MIME_TYPE,
      tool: 'quaaudio',
      originalSize,
      outputSize: buffer.length,
      savedBytes: originalSize - buffer.length,
    }
    context.asset.pipeline = pipelineResult
    context.metadata.quaAudio = pipelineResult
  }
}
