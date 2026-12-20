---
title: "Benchmarks"
description: "Measured QuaAudio compression ratios, high-frequency retention, and spatial accuracy at 48 kHz stereo against FLAC-8, MP3, Vorbis, and Opus."
image: "/brand/quaaudio.png"
order: 6
---

These numbers are produced by `bench/codec-benchmark.mjs` at 48 kHz stereo and can be reproduced locally with `ffmpeg` on your `PATH`:

```sh
pnpm run build
pnpm run bench
pnpm run bench --high-compression
```

## Comparing encoder levels

The tables below use `standard`. The reference columns come from rerunning `041092a` (container version 1) with the same input and toolchain (macOS arm64, SIMD128 WASM). Each cell reports bytes.

| Fixture | Reference Standard | Reference High | Standard | High |
| --- | ---: | ---: | ---: | ---: |
| 4s lossless | 48,010 | 39,927 | 31,917 | 31,737 |
| 12 standalone lossless files | 155,025 | 27,657 | 75,168 | 27,657 |
| 12-track solid bank | 57,535 | 8,167 | 25,096 | 8,167 |
| VBR 12× | 47,899 | 47,336 | 48,244 | 47,381 |
| VBR 16× | 35,913 | 35,913 | 35,680 | 34,838 |
| VBR 24× | 23,890 | 23,482 | 23,640 | 22,989 |

Lossless fixtures remain bit-exact across both levels; lossy fixtures use the version 2 absolute-dBFS perceptual water-filling model and unbiased UTQ quantizer, reaching 12.16×, 16.53× and 25.06× at High. The 12 lossless clips are pure periodic tones; at High the version 1 spectral coder still wins on them and is kept per cluster. Standard accepts VBR savings only when both byte-budget error and ratio error stay level or improve. The comparison codecs use bitrates derived from each run’s QAA size.

To check a separate build, append `--baseline=../reference/dist/index.js` to either benchmark command. It checks complete file sizes, backward-compatible decoding of legacy version 1 lossless and lossy streams, every bank key, and standard VBR target accuracy. Current encoders emit container version 2 for both lossless and V2 perceptual lossy streams.

## Lossless & `.qaab` solid banks

### Single-track lossless vs. FLAC-8 (4s synthetic 48 kHz stereo dialogue)

| Encoder | Source WAV | Encoded bytes | Ratio | `maxAbsDiff` | Delta vs. FLAC-8 |
| --- | --- | --- | --- | --- | --- |
| QuaAudio Lossless (`.qaa`) | 768,044 B | 31,917 B | 24.06× | 0 (bit-exact) | 39.3% smaller |
| FLAC (`-compression_level 8`) | 768,044 B | 52,583 B | 14.61× | 0 | Baseline |

### 12-clip interleaved character solid bank (12 × 1s 48 kHz stereo)

The 12 WAV files contain four synthetic waveforms repeated three times each. Identical lossless tracks can share data while keeping independent keys. Periodic signals and exact duplicates make this a favorable case.

| Layout | Total WAV | Encoded bytes | Ratio | Delta vs. separate |
| --- | --- | --- | --- | --- |
| Sum of 12 separate `.qaa` files | 2,304,528 B | 75,168 B | 30.66× | Baseline |
| Solid `.qaab` audio bank | 2,304,528 B | 25,096 B | 91.83× | 66.6% smaller |

## Perceptual Spatial VBR vs. MP3, Vorbis & Opus (3s 48 kHz stereo master)

The test master mixes harmonic chords, periodic 0.5s transients, 13.5 / 16.8 / 19.6 kHz overtones, and wide decorrelated room ambience.

### Target ratio `12:1` (~129 kbps equivalent)

| Codec | Actual ratio | Encoded bytes | Full-band SNR | 12–21.5 kHz Retention | HF LSD | ILD err | IC err |
| --- | --- | --- | --- | --- | --- | --- | --- |
| QuaAudio VBR | 11.94× | 48,244 B | +14.38 dB | +0.20 dB | 9.08 dB | 0.08 dB | 0.002 |
| MP3 (LAME) | 11.80× | 48,812 B | +12.39 dB | -3.43 dB | 58.61 dB | 0.03 dB | 0.010 |
| Ogg (Vorbis) | 5.05× | 114,131 B | +16.51 dB | -0.95 dB | 42.64 dB | 0.03 dB | 0.003 |
| Ogg (Opus) | 9.71× | 59,350 B | +21.17 dB | -0.03 dB | 14.91 dB | 0.01 dB | 0.002 |

### Target ratio `16:1` (~95 kbps equivalent)

| Codec | Actual ratio | Encoded bytes | Full-band SNR | 12–21.5 kHz Retention | HF LSD | ILD err | IC err |
| --- | --- | --- | --- | --- | --- | --- | --- |
| QuaAudio VBR | 16.14× | 35,680 B | +12.29 dB | +0.31 dB | 10.16 dB | 0.10 dB | 0.010 |
| MP3 (LAME) | 15.73× | 36,620 B | +11.95 dB | -3.95 dB | 64.48 dB | 0.03 dB | 0.011 |
| Ogg (Vorbis) | 5.05× | 114,131 B | +16.51 dB | -0.95 dB | 42.64 dB | 0.03 dB | 0.003 |
| Ogg (Opus) | 12.31× | 46,783 B | +18.83 dB | -0.03 dB | 15.72 dB | 0.01 dB | 0.002 |

### Target ratio `24:1` (~63 kbps equivalent)

| Codec | Actual ratio | Encoded bytes | Full-band SNR | 12–21.5 kHz Retention | HF LSD | ILD err | IC err |
| --- | --- | --- | --- | --- | --- | --- | --- |
| QuaAudio VBR | 24.37× | 23,640 B | +9.71 dB | +0.41 dB | 12.52 dB | 0.04 dB | 0.016 |
| MP3 (LAME) | 23.58× | 24,428 B | +9.79 dB | -91.61 dB | 83.20 dB | 0.06 dB | 0.034 |
| Ogg (Vorbis) | 5.05× | 114,131 B | +16.51 dB | -0.95 dB | 42.64 dB | 0.03 dB | 0.003 |
| Ogg (Opus) | 15.43× | 37,339 B | +18.36 dB | -0.04 dB | 15.78 dB | 0.01 dB | 0.000 |

At `24:1`, MP3 hits a brickwall lowpass dropping `12–21.5 kHz` energy by `-91.61 dB` (`83.20 dB` HF LSD), while QuaAudio VBR maintains `24.37×` compression with `+0.41 dB` high-frequency retention (`12.52 dB` HF LSD), stereo ILD error within `0.04 dB`, and IC error of `0.016`.
