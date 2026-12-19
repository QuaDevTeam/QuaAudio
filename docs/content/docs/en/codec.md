---
title: "DSP & Cleanroom IP"
description: "Inside QuaAudio's time-domain lossless coder, reversible 3-shear IntMDCT, QAA-Spatial binaural VBR, 3-stream Lazy LZ77 + rANS, and Cleanroom provenance."
image: "/brand/quaaudio.png"
order: 5
---

QuaAudio (`@quajs/quaaudio` / `quaaudio`) is derived from first-principles mathematics and public-domain literature without third-party codec libraries, copied tables, or patent-encumbered mechanisms (see [CLEANROOM.md](https://github.com/QuaDevTeam/QuaAudio/blob/main/CLEANROOM.md)).

## Lossless coding

`mode: 'lossless'` reproduces 8/16/24/32-bit integer and 32-bit float PCM bit-exactly at any sample rate. Container version 2 codes every 65,536-sample cluster with a time-domain coder (`CLUSTER_FLAG_TD`). Each cluster is self-contained, so seeking, streaming, and parallel decoding work cluster by cluster.

1. Silence trimming and zero clusters: Leading and trailing digital silence collapses into `u64` header counters; silent mid-stream clusters emit `CLUSTER_FLAG_ALL_ZERO`.
2. Float32 integerization: Float input is mapped onto one integer grid per cluster, derived from the largest exponent. Floats that came from integer PCM need no extra bits. Finer mantissa bits are stored raw, and `NaN`, infinities, denormals, and `-0` are escaped bit-exactly.
3. Wasted bits and stereo: A shared wasted-bit shift, then a per-cluster stereo mode chosen from `L/R`, `M/S` ($S = L - R$, $M = R + \lfloor S/2 \rfloor$), `L/S`, and `R/S`. Each channel strips its own wasted bits as well.
4. Adaptive linear prediction: Each channel uses forward-adaptive LPC up to order 32 on an adaptive binary block partition (1,024–16,384 samples, merged bottom-up by estimated cost). Coefficients come from a Tukey-windowed autocorrelation and the Levinson-Durbin recursion, are quantized at 12–15-bit precision, and are Rice coded. Prediction history runs across block boundaries. Blocks whose prediction sums fit in 32 bits are flagged, so decoders can use 32-bit SIMD arithmetic for them.
5. Context-modeled rANS residuals: A running mean of residual magnitudes selects one of 18 contexts and a raw-bit shift. The shifted magnitude maps to one of 72 tokens coded with static per-cluster rANS tables, and the low-order bits go to a separate raw bitstream. Two interleaved rANS states per channel, and a context that lags two samples behind, keep several independent decode chains in flight.

With `compressionLevel: 'high'`, the encoder picks the stereo mode by actual coded size, retries with finer blocks and more predictor candidates, and keeps the smallest payload, so a High cluster is never larger than a Standard one. For 8–24-bit PCM, High also lets the version 1 spectral coder below compete per cluster.

### Version 1 spectral coder (`IntMDCT`)

Version 1 files are still decoded bit-exactly. Their clusters use a reversible integer lapped cosine transform (`IntMDCT`):

- 3-shear Givens lifting: Each $2 \times 2$ rotation $R(\theta) \in SO(2)$ is quadrant-normalized into $[-\pi/2, \pi/2]$ (so shear multipliers satisfy $|s| \le 1$) and factored into three integer triangular shear steps, guaranteeing algebraic reversibility: $\text{IntMDCT}^{-1}(\text{IntMDCT}(x)) \equiv x$.
- Deterministic `Q24` polynomial trigonometry: Twiddle rotations evaluate fixed-point `Q24` integer polynomials on `i64`, avoiding platform `libm` divergence across `x86_64`, `aarch64`, and `wasm32`.

Before entropy coding, each spectral cluster passes through deterministic compaction stages selected by actual compressed byte cost:

1. Silence trimming and zero clusters, as above.
2. Reversible Mid/Side lifting: Computes $S = L - R$, $M = R + \lfloor S/2 \rfloor$ and elides zero Side channels (common in centered dialogue recordings) in 1 bit.
3. LSB zero bitplane stripping and 32-band mask: Strips unused zero LSB planes and omits completely empty spectral bands.
4. Per-channel mode competition: Picks the smallest compressed representation across Direct `IntMDCT` (`CH_MODE_SPECTRAL`), 2-tap Pre-Emphasized `IntMDCT` (`CH_MODE_PREEMPH_SPECTRAL`), and Levinson-Durbin Order-8 Integer `LPC` (`CH_MODE_WAVE_DELTA`).
5. Spectral prediction and micro-tuplet packing: Applies integer backward/forward `AR(2)` sinusoidal predictors and pitch-warped `Lag-2`, elides all-zero residual bands, and packs low-magnitude residuals as Base-3 quintets and Base-5 triplets.

## Psychoacoustic masking & `QAA-Spatial` (VBR)

With `mode: 'lossy'` and a configurable `targetRatio`:

- Adaptive Princen-Bradley TDAC switching: Combines `2048`-sample Long windows (`FRAME_SAMPLES = 1024`) and `8 × 256` Short transient windows (`SHORT_SAMPLES = 128`) connected via aliasing-free bridge windows ($\sin^2\theta + \cos^2\theta = 1$).
- Full Nyquist bandwidth: Analytical Bark/Terhardt simultaneous masking and `< 10 kHz` temporal post-masking leave `10–24 kHz` air bands unmasked, paired with energy-conserving coherent HF fine-structure restoration to prevent HF quantization artifacts.
- Binaural Spatial Stereo (`QAA-Spatial`):
  - Locks Mid/Side phase below `2.6 kHz` to preserve Interaural Time Difference (ITD);
  - Delta-codes Gram-Schmidt orthogonalized panning (`alpha`) and orthogonal diffuse Side energy (`ortho_rms`) above `2.6 kHz` to preserve Interaural Level Difference (ILD) and Interaural Coherence (IC) without collapsing ambient width to mono.
- Global two-pass Lagrangian bisection: Solves `q_db` so the encoded output tracks the requested `targetRatio`.

## Three-stream demux & solid compression

Both standalone `.qaa` clusters and cross-track `.qaab` solid chunks (`512 KiB` default structured budget, `1 MiB` LZ77 window) split structured syntax from uniform remainder bits:

- `s0` (`meta` / `ctrl`): Headers, predictor choices, band activity masks, and scale parameters;
- `s1` (`quot`): Golomb-Rice quotients;
- `s2` (`micro`): Base-3 quintet and Base-5 triplet streams;
- `rem`: Uniform Golomb-Rice remainder bits, stored outside LZ77 and rANS contexts.

Each structured stream is compressed using 1-step Lazy LZ77 with a 3-slot repeat-offset stride LRU (`rep0`, `rep1`, `rep2`) followed by multi-context 32-bit rANS (including 8-bucket logarithmic `mag_ctx8`). Across tracks in `.qaab`, QuaAudio extracts 32-band Bark spectral fingerprints, orders tracks via Greedy Nearest-Neighbor TSP within `(mode, channels, sample_rate)` groups, and optionally trains a shared 256-entry LBG spectral envelope codebook so clips with similar timbre sit next to each other inside the 1 MiB dictionary.
