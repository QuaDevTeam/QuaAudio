# QuaAudio (`@quajs/quaaudio` / `quaaudio`)

[简体中文](./README.zh-CN.md) | [Cleanroom & IP Provenance](./CLEANROOM.md)

**QuaAudio** is a cleanroom, patent-free audio codec and dual-level solid audio bank system designed for **QuaEngine** and bundled through `@quajs/quack`.

## Key Capabilities

- **Spectral Lossless by Default (`mode: 'lossless'`)**:
  - Uses an exact reversible integer lapped cosine transform (**IntMDCT**) built from 3-shear Givens lifting rotations with deterministic `Q24` integer polynomial trigonometry — 100% bit-exact across `x86_64`, `aarch64`, and `wasm32`.
  - **Multi-Stage Blank & Redundancy Elision**: Strips exact leading/trailing silence (`O(1)` header counters), skips silent mid-stream frames and clusters, collapses centered/mono-in-stereo Side channels (`S = 0`) in 1 bit, strips wasted LSB zero bitplanes, omits empty bands via a 32-band spectral activity mask, and selects the smallest compressed representation per channel across Direct `IntMDCT`, 2-tap Pre-Emphasized `IntMDCT`, and Levinson-Durbin Order-8 Integer `LPC` using backward/forward `AR(2)` sinusoidal prediction, pitch-warped `Lag-2`, and Base-3/Base-5 micro-tuple packing.
- **Perceptual & Binaural Spatial VBR (`mode: 'lossy'`, configurable `targetRatio`)**:
  - Full-bandwidth adaptive Princen-Bradley MDCT (`2048` Long / `8×256` Short with zero-aliasing bridge windows) — no 16 kHz MP3 brickwall lowpass.
  - Analytical Bark/Terhardt simultaneous + below-10 kHz temporal post-masking psychoacoustic model with **High-Frequency Air Preservation** (`10–22 kHz`) and **Coherent High-Frequency Fine-Structure Restoration**, eliminating metallic "birdies" while preserving crisp overtones and sibilance.
  - **Binaural Spatial Stereo (`QAA-Spatial`)**: Preserves exact Mid/Side phase below `2.6 kHz` (Interaural Time Difference, ITD) and delta-codes Gram-Schmidt orthogonalized panning (`alpha`) plus orthogonal diffuse Side energy (`ortho_rms`) above `2.6 kHz` (preserving both Interaural Level Difference and Interaural Coherence so wide reverbs and spatial positioning never collapse to mono).
  - Two-pass global Lagrangian VBR solver targeting user-specified compression ratios (`targetRatio: 8`, `12`, `16`, `24`, etc.).
- **Dual-Level Solid Compression (`.qaa` + `.qaab`)**:
  - **`.qaa`**: Seekable solid frame clusters demultiplexing control headers (`meta`/`ctrl`), Golomb-Rice quotients (`quot`), and Base-3/Base-5 micro-tuples (`micro`) into independent Lazy LZ77 (3-slot repeat-offset stride LRU) + multi-context 32-bit rANS (including 8-bucket logarithmic `mag_ctx8`) streams while keeping uniform Golomb-Rice remainder bits unpolluted.
  - **`.qaab`**: Cross-track Solid Audio Bank using 32-band spectral fingerprint Greedy Nearest-Neighbor TSP track ordering, a trained 256-entry LBG spectral envelope dictionary, and 1 MiB homogeneous 3-stream solid chunks across dialogue lines, SFX, and BGM. Integrates into Quack QPKs via deterministic 48-byte `QAAR` pointer stubs so logical asset paths (`audio/bgm/night.ogg`, `voice/ch01/001.ogg`) remain unchanged.

## Benchmark Highlights (V2, 48 kHz Stereo)

- **Lossless Galgame Voice (4s, 768,044 B WAV)**: **48,003 B (`16.00x`, `maxAbsDiff = 0`)** — **8.7% smaller than FLAC-8** (`52,583 B`, `14.61x`).
- **Lossless 12-Clip Interleaved Character Solid Bank (2,304,528 B WAV)**: Separate `.qaa` `155,028 B` (`14.87x`) → **Solid `.qaab` `75,969 B` (`30.34x`, `-51.0%` extra solid savings)**.
- **Perceptual Spatial VBR vs MP3 / Vorbis / Opus (48 kHz Stereo Master)**:
  - `12:1` (~128 kbps): **`12.03x` (`47,899 B`)**, 12–21.5 kHz Retention `+0.10 dB`, **HF LSD `10.20 dB`**, **ILD err `0.10 dB`** (vs MP3 HF LSD `58.61 dB`, Vorbis `42.64 dB`, Opus `14.96 dB`).
  - `16:1` (~95 kbps): **`16.21x` (`35,528 B`)**, Retention `-0.10 dB`, **HF LSD `11.08 dB`**, **ILD err `0.12 dB`** (vs MP3 HF LSD `64.48 dB`).
  - `24:1` (~66 kbps): **`23.43x` (`24,588 B`)**, Retention `+0.17 dB`, **HF LSD `12.24 dB`** (vs MP3 `-91.61 dB` brickwall / `83.20 dB` LSD).

## Quick Start

### TypeScript / JavaScript (`@quajs/quaaudio`)

```ts
import { decodeQuaAudio, encodePcmToQuaAudio } from '@quajs/quaaudio'

// 1. Default: Bit-exact Spectral Lossless + Solid Clusters
const losslessQaa = await encodePcmToQuaAudio(pcmInt16, {
  sampleRate: 48000,
  channels: 2,
})

// 2. Perceptual Spatial VBR with Target Compression Ratio (e.g. 12:1)
const lossyQaa = await encodePcmToQuaAudio(pcmFloat32, {
  sampleRate: 48000,
  channels: 2,
  mode: 'lossy',
  targetRatio: 12,
})

const decoded = await decodeQuaAudio(lossyQaa)
```

### Quack Bundling (`@quajs/quack`)

```ts
import { defineConfig } from '@quajs/quack'

export default defineConfig({
  source: './assets',
  output: './dist/game.qpk',
  format: 'qpk',
  // Default lossless cross-track solid audio bank (.qaab + QAAR pointers):
  solidAudio: true,
  // Or configure perceptual VBR with a target compression ratio:
  // solidAudio: { mode: 'lossy', targetRatio: 12 },
})
```

### CLI (`quaaudio`)

```bash
# Lossless encode (default)
quaaudio encode input.wav -o output.qaa

# Lossy VBR encode targeting 12:1 compression ratio
quaaudio encode input.wav -o output.qaa --lossy --ratio 12

# Build a multi-track solid audio bank (.qaab)
quaaudio bank ./assets/audio -o ./dist/audio.qaab

# Inspect .qaa or .qaab
quaaudio info ./dist/audio.qaab
```

## License

Apache-2.0
