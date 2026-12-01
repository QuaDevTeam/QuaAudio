---
title: "V2 benchmarks"
description: "Measured QuaAudio V2 compression ratios, high-frequency retention, and spatial accuracy at 48 kHz stereo against FLAC-8, MP3, Vorbis, and Opus."
image: "/brand/quaaudio.png"
order: 6
---

These figures come directly from `bench/codec-benchmark.mjs` running against QuaAudio V2 at 48 kHz stereo. You can reproduce them locally whenever `ffmpeg` is available on your `PATH`.

## Reproducing locally

```sh
pnpm run build
pnpm run bench
```

## 1. Spectral lossless & `.qaab` solid banks

### Single-track lossless vs. FLAC-8 (4s 48 kHz stereo dialogue)

| Encoder | Source WAV | Encoded bytes | Ratio | `maxAbsDiff` | Delta vs. FLAC-8 |
| --- | --- | --- | --- | --- | --- |
| **QuaAudio Lossless (`.qaa`)** | 768,044 B | **48,003 B** | **16.00×** | **0 (bit-exact)** | **-8.7% smaller** |
| FLAC (`-compression_level 8`) | 768,044 B | 52,583 B | 14.61× | 0 | Baseline |

### 12-clip interleaved character solid bank (12 × 1s 48 kHz stereo)

Filenames deliberately interleave four speakers (`scene_{idx}_char_{idx % 4}`) to exercise Bark fingerprint TSP reordering and the 1 MiB cross-track dictionary:

| Layout | Total WAV | Encoded bytes | Ratio | Extra solid savings |
| --- | --- | --- | --- | --- |
| Sum of 12 separate `.qaa` files | 2,304,528 B | 155,028 B | 14.87× | — |
| **Solid `.qaab` audio bank** | 2,304,528 B | **75,969 B** | **30.34×** | **-51.0%** |

## 2. Perceptual Spatial VBR vs. MP3, Vorbis & Opus (3s 48 kHz stereo master)

The test master blends harmonic chords, periodic 0.5s transients, 13.5 / 16.8 / 19.6 kHz high-frequency overtones, and wide decorrelated room ambience:

### Target ratio `12:1` (~128 kbps equivalent)

| Codec | Actual ratio | Encoded bytes | 12–21.5 kHz Retention | HF LSD | ILD err | IC err |
| --- | --- | --- | --- | --- | --- | --- |
| **QuaAudio VBR** | **12.03×** | **47,899 B** | **+0.10 dB** | **10.20 dB** | 0.10 dB | 0.056 |
| MP3 (LAME) | 11.80× | 48,812 B | -3.43 dB | 58.61 dB | 0.03 dB | 0.010 |
| Ogg (Vorbis) | 5.05× | 114,131 B | -0.95 dB | 42.64 dB | 0.03 dB | 0.003 |
| Ogg (Opus) | 9.76× | 58,987 B | -0.06 dB | 14.96 dB | 0.01 dB | 0.002 |

### Target ratio `16:1` (~95 kbps equivalent)

| Codec | Actual ratio | Encoded bytes | 12–21.5 kHz Retention | HF LSD | ILD err | IC err |
| --- | --- | --- | --- | --- | --- | --- |
| **QuaAudio VBR** | **16.21×** | **35,528 B** | **-0.10 dB** | **11.08 dB** | 0.12 dB | 0.080 |
| MP3 (LAME) | 15.73× | 36,620 B | -3.95 dB | 64.48 dB | 0.03 dB | 0.011 |
| Ogg (Vorbis) | 5.05× | 114,131 B | -0.95 dB | 42.64 dB | 0.03 dB | 0.003 |
| Ogg (Opus) | 12.31× | 46,783 B | -0.03 dB | 15.72 dB | 0.01 dB | 0.002 |

### Target ratio `24:1` (~66 kbps equivalent)

| Codec | Actual ratio | Encoded bytes | 12–21.5 kHz Retention | HF LSD | ILD err | IC err |
| --- | --- | --- | --- | --- | --- | --- |
| **QuaAudio VBR** | **23.43×** | **24,588 B** | **+0.17 dB** | **12.24 dB** | 0.49 dB | 0.201 |
| MP3 (LAME) | 23.58× | 24,428 B | -91.61 dB | 83.20 dB | 0.06 dB | 0.034 |
| Ogg (Vorbis) | 5.05× | 114,131 B | -0.95 dB | 42.64 dB | 0.03 dB | 0.003 |
| Ogg (Opus) | 15.02× | 38,354 B | -0.05 dB | 15.76 dB | 0.01 dB | 0.000 |

> **Takeaway:** At `24:1`, MP3 hits a brickwall lowpass dropping `12–21.5 kHz` energy by `-91.61 dB` (`83.20 dB` HF LSD), whereas QuaAudio VBR tracks `23.43×` cleanly while keeping high-frequency retention at `+0.17 dB` (`12.24 dB` HF LSD) and preserving stereo ILD within `0.49 dB`.
