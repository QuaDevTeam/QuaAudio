# QuaAudio Cleanroom & Intellectual Property Provenance

`QuaAudio` (`@quajs/quaaudio` / `quaaudio`) is an original cleanroom implementation written for QuaEngine without third-party codec libraries, copied tables, or patent-encumbered mechanisms.

## Mathematical & Algorithmic Foundations

Every component in QuaAudio is derived from first-principles mathematics, public-domain literature, or foundational publications whose patent terms have expired:

1. **Lapped Orthogonal Cosine Transform (MDCT / IMDCT)**
   - Derived analytically from the Time-Domain Aliasing Cancellation (TDAC) formulation of Princen & Bradley (1986) and classical $N/2$-point complex FFT decomposition of DCT-IV (Cooley & Tukey, 1965; Makhoul, 1980).
   - Window slopes satisfy $\sin^2\theta + \cos^2\theta = 1$ using the smooth sine-squared Princen-Bradley curve, computed analytically without copied lookup tables.

2. **Time-Domain Lossless Coding (container version 2)**
   - Forward-adaptive linear prediction up to order 32: Tukey-windowed (Tukey, 1967) autocorrelation solved with the Levinson-Durbin recursion (Levinson, 1947; Durbin, 1960), quantized coefficients sent as side information (the classical forward-adaptive predictive coding of Atal & Schroeder, 1970), and integer prediction with arithmetic right shifts.
   - Adaptive binary block partition chosen by bottom-up dynamic programming (Bellman, 1957) over estimated coding cost; coefficient side information uses Golomb-Rice codes (Golomb, 1966; Rice, 1979).
   - Residual coding with static per-cluster rANS tables (Duda, 2009/2013, public domain). The context is the running mean of residual magnitudes, an adaptive form of Golomb-Rice parameter estimation (Rice, 1979); low-order bits are stored raw.
   - Float32 support derives from the IEEE-754 binary32 layout alone: samples are aligned to one per-cluster integer grid, and the remaining mantissa bits and special values are stored verbatim.
   - Stereo decorrelation reuses the reversible Mid/Side lifting below and adds `L/S` / `R/S` pairs; all arithmetic is integer, so `x86_64`, `aarch64`, and `wasm32` decode bit-exactly.

3. **Reversible Integer Lapped Cosine Transform (`IntMDCT`) for Version 1 Spectral Lossless Coding**
   - Factorizes $2\times 2$ orthogonal Givens rotations $R(\theta) \in SO(2)$ into three triangular integer shear (lifting) steps (Paeth, 1986; Daubechies & Sweldens, 1998) after quadrant normalization into $[-\pi/2, \pi/2]$ so all shear multipliers satisfy $|s| \le 1$.
   - Uses deterministic fixed-point integer polynomial trigonometry (`Q24` on `i64`), ensuring bit-exact lossless reversibility across `x86_64`, `aarch64`, and `wasm32` without platform `libm` divergence.

4. **Multi-Stage Blank & Redundancy Elision**
   - Leading/trailing digital silence sample counters.
   - Mid-stream blank/silent frame run-length skipping.
   - Per-cluster reversible Mid/Side integer lifting ($S = L - R$, $M = R + \lfloor S/2 \rfloor$) with 1-bit empty-channel elision for centered/mono-in-stereo assets.
   - Per-cluster LSB wasted-bit shift detection and spectral 32-band activity bitmasks skipping empty frequency bands.
   - Reversible deterministic pure-integer backward-adaptive 2nd-order sinusoidal spectral prediction (`AR(2)`), forward band `AR(2)`, pitch-warped `Lag-2` frame tracking, and classical Levinson-Durbin (1947/1960) integer `LPC-8` competition.

5. **Perceptual Psychoacoustic & Binaural Spatial VBR Model (container version 2)**
   - Analytical critical-band (Bark) scale mapping (Zwicker, 1961; Traunmüller, 1990) spanning 0 Hz to Nyquist with Parseval bandwidth normalization $10\log_{10}(W_b/N)$ and no artificial 16 kHz brickwall cutoff.
   - Absolute-dBFS Threshold of Hearing (Terhardt, 1979) floor paired with critical-band simultaneous basilar-membrane spreading, temporal post-masking below 10 kHz (Zwicker, 1961/1967), joint Mid+Side noise-floor water-filling, and zero-bit spectral-curvature tonality protection.
   - Unbiased Uniform-Threshold Dead-Zone Quantization (UTQ) with Laplacian centroid reconstruction, supporting both single-pass Constant-Perceptual-Quality VBR (`quality` $\in [0, 1]$) and two-pass Safeguarded Log-Secant ratio-targeted VBR (`targetRatio`).
   - Binaural spatial preservation combining full-band real scalar Mid-projection ($\alpha_b$, preserving Interaural Level Difference from 0 Hz to Nyquist without phase shift) with phase-locked orthogonal residuals below 1.5 kHz (preserving Rayleigh 1907 Interaural Time Difference) and Gram-Schmidt quadrature diffuse energy ($\|S_{\perp,b}\|$) restoration above 1.5 kHz (preserving Interaural Coherence).
   - Non-destructive in-domain MDCT high-frequency (`> 5.5 kHz`) coherent fine-structure restoration with zero rescaling of surviving low/mid quantized bins (no QMF filterbank and no MPEG SBR constructs).

6. **Entropy Coding & Dual-Level Solid Compression (`.qaa` + `.qaab`)**
   - rANS (Range Asymmetric Numeral Systems): Invented and dedicated to the public domain by Jarek Duda (2009, 2013), extended with 4-bucket and 8-bucket logarithmic Order-1 contexts (`mag_ctx8`).
   - Homogeneous sub-stream demultiplexing & Golomb-Rice split: Separates control headers (`meta`/`ctrl`), Golomb-Rice (1966/1979) quotients (`quot`), Base-3 quintet / Base-5 triplet packed micro-tuplets (`micro`), and uniform thermal remainder bits (`rem`).
   - Lazy sliding-window solid match coding: Classical Ziv-Lempel (LZ77, 1977) hash-chain match finder with 1-step lazy lookahead and a 3-slot repeat-offset stride LRU (`rep0`, `rep1`, `rep2`) across frame clusters (`.qaa`) and multi-track solid banks (`.qaab`).
   - Acoustic fingerprint TSP track ordering & shared envelope VQ: Normalized 32-band Bark spectral fingerprints ordered via deterministic greedy nearest-neighbor TSP within `(mode, channels, sample_rate)` groups, paired with classical Linde-Buzo-Gray (LBG, 1980) 256-entry vector quantization for `.qaab` banks.

7. **Bandlimited Windowed-Sinc Sample-Rate Conversion (`dsp::resample`)**
   - Continuous symmetric low-pass sinc kernel windowed by the zeroth-order modified Bessel ($I_0$) Kaiser window (Kaiser, 1974) using the continuous-time bandlimited interpolation formulation of Smith & Gossett (1984), with automatic anti-aliasing filter widening ($\min(1, f_{\text{out}}/f_{\text{in}})$) for decimation, exact rational polyphase tap precomputation for reduced denominators $\le 1024$, and per-phase unity-DC normalization.
