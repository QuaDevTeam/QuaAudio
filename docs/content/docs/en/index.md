---
title: "QuaAudio handbook"
description: "Explore QuaAudio's cleanroom architecture, dual-level solid compression, and integration across TypeScript, Rust, and Quack."
image: "/brand/quaaudio.png"
order: 0
---

**QuaAudio** (`@quajs/quaaudio` / `quaaudio`) is an original, cleanroom, patent-free audio codec and dual-level solid audio bank system engineered for **QuaEngine**. Its core DSP and entropy engine is written in pure Rust and compiles deterministically into a native Rust crate, a standalone CLI, and a self-contained WebAssembly binary embedded in the npm package.

## Architecture & data flow

```text
Source PCM / WAV / FFmpeg input (.ogg / .mp3 / .flac / .m4a)
   │
   ├──▶ Mode 1: Spectral Lossless (default, mode: 'lossless')
   │       └─ Q24 IntMDCT + 6-stage silence & redundancy elision ──▶ 100% bit-exact PCM
   │
   └──▶ Mode 2: Perceptual Spatial VBR (mode: 'lossy', targetRatio)
           └─ Full-band MDCT + Bark/Terhardt masking + QAA-Spatial ──▶ ratio-targeted VBR
   │
   ├──▶ Single-track seekable solid file (.qaa / QAA1)
   │       └─ 64-frame clusters (~1.36s @ 48 kHz) split into meta / quot / micro streams
   │
   └──▶ Cross-track solid audio bank (.qaab / QAAB + QAAR stubs)
           └─ 32-band Bark TSP ordering + LBG envelope codebook + 1 MiB solid chunks
```

## Choosing a format and mode

| Workload | Recommended artifact | Key properties | When to choose |
| --- | --- | --- | --- |
| Voice lines, SFX, short cues | **Solid `.qaab` + `QAAR` stub** | Acoustic TSP clustering, shared LBG codebook, 1 MiB cross-track dictionary | Default bundling path for clips `< 15s` in Quack bundles |
| Long background music (BGM) | **Standalone `.qaa` (lossless or VBR)** | `O(1)`-memory `QaaStreamDecoder`, `O(log C)` sample-accurate seeking | Tracks `>= 15s` to avoid holding whole-bank memory spikes during streaming |
| Archival & bit-exact playback | **`.qaa` Spectral Lossless (default)** | 3-shear `IntMDCT` + pre-emphasis / `LPC-8` competition, `maxAbsDiff = 0` | Bit-exact determinism across `x86_64`, `aarch64`, and `wasm32` |
| Strict bundle size budgets | **`.qaa` Perceptual Spatial VBR** | Full Nyquist bandwidth, HF air restoration, `QAA-Spatial` stereo width | Target exact compression ratios (`12:1`, `16:1`, `24:1`, etc.) |

> **Try it live:** The homepage specimen embeds a real wind-chime phrase encoded as Lossless `.qaa`, Spatial VBR `12×`, and a 4-track `.qaab` solid bank—decode and inspect them live in browser WebAssembly on the [landing page](/en).

## Reading guide

### Integration guides

- [**TypeScript & WebAudio**](/docs/en/typescript) — Encode PCM or WAV buffers, inspect headers without WASM, decode directly into WebAudio `AudioBuffer` instances, or resolve legacy WAV fallbacks via `@quajs/quaaudio`.
- [**Rust & cluster streaming**](/docs/en/rust) — Use the `quaaudio` crate natively, stream long tracks in bounded memory with `QaaStreamDecoder`, and serve dialogue clips through `SolidBankArchive`.
- [**Quack solid bundling**](/docs/en/quack) — Partition short clips and long BGM automatically with `packAudioAssetsIntoSolidBank` and `QuaAudioPlugin` while keeping logical asset paths intact.
- [**CLI reference**](/docs/en/cli) — Run `quaaudio encode`, `decode`, `bank`, `extract`, and `info` from your terminal or asset pipelines.

### Internals, benchmarks & reference

- [**DSP & Cleanroom IP**](/docs/en/codec) — Reversible 3-shear `IntMDCT`, multi-stage redundancy elision, `QAA-Spatial` binaural coding, 3-stream Lazy LZ77 + rANS, and mathematical provenance (`CLEANROOM.md`).
- [**V2 benchmarks**](/docs/en/benchmarks) — Measured V2 results at 48 kHz stereo against FLAC-8, MP3 (LAME), Ogg Vorbis, and Opus, plus instructions for running `pnpm run bench`.
- [**Container specifications**](/docs/en/formats) — Byte-accurate wire layouts for `QAA1`, `QAAB`, and `QAAR` along with registered MIME types.
- [**API Reference**](/docs/en/api) — Complete symbol documentation for [TypeScript](/docs/en/api/typescript) and [Rust](/docs/en/api/rust).
