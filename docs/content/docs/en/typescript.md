---
title: "TypeScript & WebAudio"
description: "Encode PCM or WAV audio, inspect containers without WASM, and decode .qaa streams or QAAR pointers into WebAudio AudioBuffers."
image: "/brand/quaaudio.png"
order: 1
---

`@quajs/quaaudio` embeds the cleanroom WebAssembly codec binary inline as Base64 (`src/wasm-binary.generated.ts`), requiring no external `.wasm` hosting or fetch configuration. It runs identically in browsers, Node.js (`>= 20.0.0`), Cloudflare Workers, and constrained JavaScript realms. Full signatures and field definitions are in the [TypeScript API Reference](/docs/en/api/typescript).

## Package installation & subpaths

```sh
pnpm add @quajs/quaaudio
```

The package exports six runtime-focused ESM entry points.

| Entry | Target environment | Responsibility |
| --- | --- | --- |
| `@quajs/quaaudio` | Browser / Node / Worker | PCM & WAV encode/decode, `.qaab` bank builder & mounted decode, header helpers |
| `@quajs/quaaudio/decoder` | Browser / Node / Worker | Playback-only WASM for standalone tracks and mounted banks |
| `@quajs/quaaudio/web-audio` | Browser WebAudio | Direct `AudioBuffer` decoding for standalone `.qaa` tracks and `QAAR` bank pointers |
| `@quajs/quaaudio/assets` | Generic JS / legacy hosts | Resolve `.qaa` or `QAAR` payloads into standard RIFF/WAVE bytes on demand |
| `@quajs/quaaudio/quack` | Node.js build pipelines | Quack bundler `packAudioAssetsIntoSolidBank` and `QuaAudioPlugin` |
| `@quajs/quaaudio/header` | Bare JS / QuickJS realms | Zero-WASM magic checks and pure `DataView` header/pointer parsing |

## Encoding PCM and WAV

Set `compressionLevel: 'high'` on `encodePcmToQuaAudio` or `encodeWavToQuaAudio` for offline encoding. Pass `'high'` as the third argument of `buildSolidBankFromWavs(tracks, undefined, 'high')` to keep the default chunk budget. The default level is `'standard'`.

### Encoding raw PCM arrays

`encodePcmToQuaAudio` accepts interleaved `Int16Array`, `Int32Array`, or `Float32Array` samples. Lossless mode is the default and restores the input bit for bit. Without `precision`, `Int16Array` input selects `'int16'`, `Int32Array` selects `'int24'`, and lossless `Float32Array` input selects `'float32'`, which keeps every float bit pattern (including `NaN`, infinities, and `-0`). Use `'int32'` for full 32-bit integers. Requesting an integer `precision` for `Float32Array` input quantizes `[-1, 1]` to that bit depth first. `encodeWavToQuaAudio` keeps the WAV's own format: 8/16/24/32-bit integer or 32-bit float.

```ts
import { decodeQuaAudio, encodePcmToQuaAudio } from '@quajs/quaaudio'

// Default: lossless (bit-exact recovery)
const losslessQaa = await encodePcmToQuaAudio(pcmInt16, {
  sampleRate: 48000,
  channels: 2,
})

// Perceptual spatial VBR targeting a specific ratio (e.g. 12:1)
const lossyQaa = await encodePcmToQuaAudio(pcmFloat32, {
  sampleRate: 48000,
  channels: 2,
  mode: 'lossy',
  targetRatio: 12,
  precision: 'int16',
})

const decoded = await decodeQuaAudio(losslessQaa)
// Lossless decodes also expose exact samples in decoded.exactPcmI32
// (IEEE-754 bit patterns for 'float32'); encodeDecodedToWav writes the original format
```

### Encoding WAV files and solid banks

When working with RIFF/WAVE files directly, use `encodeWavToQuaAudio` or pack multiple tracks into one cross-track `.qaab` solid bank with `buildSolidBankFromWavs`:

```ts
import {
  buildSolidBankFromWavs,
  decodeSolidBankTrack,
  encodeWavToQuaAudio,
} from '@quajs/quaaudio'

const qaa = await encodeWavToQuaAudio(wavBytes, { mode: 'lossless' })

const bankBytes = await buildSolidBankFromWavs([
  { key: 'voice/ch01/001.wav', wavBytes: clip1Wav, mode: 'lossless' },
  { key: 'voice/ch01/002.wav', wavBytes: clip2Wav, mode: 'lossless' },
])

const line1 = await decodeSolidBankTrack(bankBytes, 'voice/ch01/001.wav')
```

## Mounted `.qaab` LRU handles in WASM

Repeatedly decoding clips from the same `.qaab` bank uses a `WeakMap` keyed by the `Uint8Array` instance and a 4-slot bounded LRU handle cache inside WASM:

- The first `decodeSolidBankTrack(bankBytes, trackKey)` mounts `bankBytes`, verifies its CRC-32, and parses the directory once.
- Subsequent calls with the same `bankBytes` instance pass only the track key string to WASM.
- If a fifth distinct bank evicts an older handle (`-2`), the JS wrapper re-mounts and retries automatically.
- Call `await unmountSolidBank(bankBytes)` to eagerly release WASM memory when unloading a scene or asset bundle.

## Playing directly in WebAudio

`@quajs/quaaudio/web-audio` converts `.qaa` streams or `QAAR` solid-bank pointers into 32-bit float `AudioBuffer` objects, bypassing browser MP3/Ogg resamplers and lowpass filters:

```ts
import { decodeQuaAudioToAudioBuffer } from '@quajs/quaaudio/web-audio'

async function playAsset(
  audioCtx: AudioContext,
  assetBytes: Uint8Array,
  loadBankAsset: (bankAssetName: string) => Promise<Uint8Array>,
) {
  const audioBuffer = await decodeQuaAudioToAudioBuffer(
    audioCtx,
    assetBytes,
    loadBankAsset, // Invoked only for QAAR pointers, with leading 'data/' stripped
  )

  const source = audioCtx.createBufferSource()
  source.buffer = audioBuffer
  source.connect(audioCtx.destination)
  source.start()
  return source
}
```

For legacy sinks that require standard WAV bytes, `@quajs/quaaudio/assets` exposes `resolveQuaAudioToWavBytes`, which resolves `.qaa` or `QAAR` payloads to RIFF/WAVE and passes non-QuaAudio buffers through unchanged:

```ts
import { resolveQuaAudioToWavBytes } from '@quajs/quaaudio/assets'

const wavBytes = await resolveQuaAudioToWavBytes(assetBytes, {
  loadDataAsset: name => qpkBundle.readData(name),
})
```

## Zero-WASM header inspection

`@quajs/quaaudio/header` (also re-exported from the root entry) parses headers and pointers in pure JavaScript without loading WASM. UTF-8 `TextEncoder` / `TextDecoder` instances are created lazily on first use so the module imports cleanly inside minimal QuickJS realms:

```ts
import {
  inspectQuaAudio,
  isQuaAudio,
  isQuaAudioBank,
  isQuaAudioPointer,
  parseQuaAudioPointer,
} from '@quajs/quaaudio/header'

if (isQuaAudio(bytes)) {
  const info = inspectQuaAudio(bytes)
  console.log(info.mode, info.sampleRate, info.leadingSilentSamples)
} else if (isQuaAudioPointer(bytes)) {
  const ptr = parseQuaAudioPointer(bytes)
  console.log(ptr.bankPath, ptr.trackKey, ptr.durationSeconds)
}
```
