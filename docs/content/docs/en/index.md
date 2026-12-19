---
title: "QuaAudio handbook"
description: "Explore QuaAudio's cleanroom architecture, dual-level solid compression, and integration across TypeScript, Rust, and Quack."
image: "/brand/quaaudio.png"
order: 0
---

QuaAudio (`@quajs/quaaudio` / `quaaudio`) is an original cleanroom audio codec and dual-level solid bank system built for QuaEngine. Its core DSP and entropy engine is written in pure Rust and compiles deterministically into a native Rust crate, a standalone CLI, and a self-contained WebAssembly binary embedded in the npm package.

## Encoding paths & containers

The encoder accepts raw PCM, WAV, or `ffmpeg`-decoded source audio (`.ogg` / `.mp3` / `.flac` / `.m4a`) in two modes:

- Lossless (default, `mode: 'lossless'`): adaptive linear prediction and context-modeled rANS restore 8/16/24/32-bit integer and 32-bit float PCM bit-exactly at any sample rate.
- Perceptual Spatial VBR (`mode: 'lossy'`, `targetRatio`): combines full-band MDCT, Bark/Terhardt masking, and `QAA-Spatial` binaural coding to hit a target compression ratio.

Outputs are packaged into two container levels: standalone seekable `.qaa` tracks (`QAA1`, 64-frame clusters of ~1.36s at 48 kHz split into `meta`/`quot`/`micro` solid streams), and cross-track `.qaab` solid banks (32-band Bark TSP ordering with a shared LBG envelope codebook and 1 MiB compression window) paired with compact `QAAR` pointer stubs.

## Choosing a format and mode

| Workload | Recommended artifact | Key properties | When to choose |
| --- | --- | --- | --- |
| Voice lines, SFX, short cues | Solid `.qaab` + `QAAR` stub | Acoustic TSP clustering, shared LBG codebook, 1 MiB cross-track dictionary | Default bundling path for clips `< 15s` in Quack bundles |
| Long background music (BGM) | Standalone `.qaa` (lossless or VBR) | `O(1)`-memory `QaaStreamDecoder`, `O(log C)` sample-accurate seeking | Tracks `>= 15s` to avoid decompressing an entire multi-track chunk |
| Archival & bit-exact playback | `.qaa` Lossless (default) | Adaptive-block LPC (order <= 32) + stereo decorrelation + context-modeled rANS, `maxAbsDiff = 0` | Bit-exact determinism across `x86_64`, `aarch64`, and `wasm32` |
| Strict bundle size budgets | `.qaa` Perceptual Spatial VBR | Full Nyquist bandwidth, HF restoration, `QAA-Spatial` stereo width | Ratio-targeted builds (`12:1`, `16:1`, `24:1`, etc.) |

You can also decode and listen to Lossless `.qaa`, Spatial VBR `12×`, and a 4-track `.qaab` solid bank directly in browser WebAssembly on the [landing page](/en).

## Reading guide

### Integration guides

- [TypeScript & WebAudio](/docs/en/typescript): Encode PCM or WAV buffers, inspect headers without WASM, decode into WebAudio `AudioBuffer` instances, or resolve WAV fallbacks via `@quajs/quaaudio`.
- [Rust & cluster streaming](/docs/en/rust): Use the `quaaudio` crate natively, stream long tracks in bounded memory with `QaaStreamDecoder`, and serve dialogue clips through `SolidBankArchive`.
- [Quack solid bundling](/docs/en/quack): Partition short clips and long BGM with `packAudioAssetsIntoSolidBank` and `QuaAudioPlugin` while keeping logical asset paths intact.
- [CLI reference](/docs/en/cli): Run `quaaudio encode`, `decode`, `bank`, `extract`, and `info` from your terminal or asset pipelines.

### Internals, benchmarks & reference

- [DSP & Cleanroom IP](/docs/en/codec): Time-domain lossless coding, the version 1 `IntMDCT` coder, `QAA-Spatial` binaural coding, 3-stream Lazy LZ77 + rANS, and mathematical provenance (`CLEANROOM.md`).
- [Benchmarks](/docs/en/benchmarks): Measured results at 48 kHz stereo against FLAC-8, MP3 (LAME), Ogg Vorbis, and Opus, plus instructions for running `pnpm run bench`.
- [Container specifications](/docs/en/formats): Byte-accurate layouts for `QAA1`, `QAAB`, and `QAAR` along with registered MIME types.
- [API Reference](/docs/en/api): Complete symbol documentation for [TypeScript](/docs/en/api/typescript) and [Rust](/docs/en/api/rust).
