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
| VBR 12× | 47,899 | 47,336 | 47,899 | 47,336 |
| VBR 16× | 35,913 | 35,913 | 35,913 | 35,913 |
| VBR 24× | 23,890 | 23,482 | 23,890 | 23,482 |

Both levels produced identical PCM to the reference for each fixture. The 12 lossless clips are pure periodic tones; at High the version 1 spectral coder still wins on them and is kept per cluster. Standard accepts VBR savings only when both byte-budget error and ratio error stay level or improve. High spends extra encoding time on lossless prediction and can overshoot VBR targets. The actual ratios here were 12.17×, 16.04× and 24.53×. The comparison codecs use bitrates derived from each run’s QAA size.

To check a separate build, append `--baseline=../reference/dist/index.js` to either benchmark command. It checks complete file sizes, old and new decoder compatibility, every bank key, bit-exact decoded PCM and standard VBR target accuracy. Old decoders are only run on new files whose container version did not change: lossless files moved to version 2, lossy files stay at version 1.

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

### Target ratio `12:1` (~128 kbps equivalent)

| Codec | Actual ratio | Encoded bytes | 12–21.5 kHz Retention | HF LSD | ILD err | IC err |
| --- | --- | --- | --- | --- | --- | --- |
| QuaAudio VBR | 12.03× | 47,899 B | +0.10 dB | 10.20 dB | 0.10 dB | 0.056 |
| MP3 (LAME) | 11.80× | 48,812 B | -3.43 dB | 58.61 dB | 0.03 dB | 0.010 |
| Ogg (Vorbis) | 5.05× | 114,131 B | -0.95 dB | 42.64 dB | 0.03 dB | 0.003 |
| Ogg (Opus) | 9.76× | 58,987 B | -0.06 dB | 14.96 dB | 0.01 dB | 0.002 |

### Target ratio `16:1` (~96 kbps equivalent)

| Codec | Actual ratio | Encoded bytes | 12–21.5 kHz Retention | HF LSD | ILD err | IC err |
| --- | --- | --- | --- | --- | --- | --- |
| QuaAudio VBR | 16.04× | 35,913 B | +0.05 dB | 10.88 dB | 0.11 dB | 0.080 |
| MP3 (LAME) | 15.73× | 36,620 B | -3.95 dB | 64.48 dB | 0.03 dB | 0.011 |
| Ogg (Vorbis) | 5.05× | 114,131 B | -0.95 dB | 42.64 dB | 0.03 dB | 0.003 |
| Ogg (Opus) | 12.25× | 47,022 B | -0.02 dB | 15.72 dB | 0.01 dB | 0.002 |

### Target ratio `24:1` (~64 kbps equivalent)

| Codec | Actual ratio | Encoded bytes | 12–21.5 kHz Retention | HF LSD | ILD err | IC err |
| --- | --- | --- | --- | --- | --- | --- |
| QuaAudio VBR | 24.11× | 23,890 B | +0.06 dB | 11.91 dB | 0.68 dB | 0.242 |
| MP3 (LAME) | 23.58× | 24,428 B | -91.61 dB | 83.20 dB | 0.06 dB | 0.034 |
| Ogg (Vorbis) | 5.05× | 114,131 B | -0.95 dB | 42.64 dB | 0.03 dB | 0.003 |
| Ogg (Opus) | 15.26× | 37,742 B | -0.04 dB | 15.75 dB | 0.01 dB | 0.000 |

At `24:1`, MP3 hits a brickwall lowpass dropping `12–21.5 kHz` energy by `-91.61 dB` (`83.20 dB` HF LSD), while QuaAudio VBR maintains `24.11×` compression with `+0.06 dB` high-frequency retention (`11.91 dB` HF LSD) and stereo ILD error within `0.68 dB`.
