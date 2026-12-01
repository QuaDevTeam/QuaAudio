# QuaAudio Cleanroom & Intellectual Property Provenance

`QuaAudio` (`@quajs/quaaudio` / `quaaudio`) is an original cleanroom implementation written for QuaEngine without third-party codec libraries, copied tables, or patent-encumbered mechanisms.

## Mathematical & Algorithmic Foundations

Every component in QuaAudio is derived from first-principles mathematics, public-domain literature, or foundational publications whose patent terms have expired:

1. **Lapped Orthogonal Cosine Transform (MDCT / IMDCT)**
   - Derived analytically from the Time-Domain Aliasing Cancellation (TDAC) formulation of Princen & Bradley (1986) and classical $N/2$-point complex FFT decomposition of DCT-IV (Cooley & Tukey, 1965; Makhoul, 1980).
   - Window slopes satisfy $\sin^2\theta + \cos^2\theta = 1$ using the smooth sine-squared Princen-Bradley curve, computed analytically without copied lookup tables.

2. **Reversible Integer Lapped Cosine Transform (`IntMDCT`) for Spectral Lossless Coding**
   - Factorizes $2\times 2$ orthogonal Givens rotations $R(\theta) \in SO(2)$ into three triangular integer shear (lifting) steps (Paeth, 1986; Daubechies & Sweldens, 1998) after quadrant normalization into $[-\pi/2, \pi/2]$ so all shear multipliers satisfy $|s| \le 1$.
   - Uses deterministic fixed-point integer polynomial trigonometry (`Q24` on `i64`), ensuring bit-exact lossless reversibility across `x86_64`, `aarch64`, and `wasm32` without platform `libm` divergence.

3. **Multi-Stage Blank & Redundancy Elision**
   - Leading/trailing digital silence sample counters.
   - Mid-stream blank/silent frame run-length skipping.
   - Per-cluster reversible Mid/Side integer lifting ($S = L - R$, $M = R + \lfloor S/2 \rfloor$) with 1-bit empty-channel elision for centered/mono-in-stereo assets.
   - Per-cluster LSB wasted-bit shift detection and spectral 32-band activity bitmasks skipping empty frequency bands.
   - Reversible deterministic pure-integer backward-adaptive 2nd-order sinusoidal spectral prediction (`AR(2)`), forward band `AR(2)`, pitch-warped `Lag-2` frame tracking, and classical Levinson-Durbin (1947/1960) integer `LPC-8` competition.

4. **Perceptual Psychoacoustic & Binaural Spatial VBR Model**
   - Analytical critical-band (Bark) scale mapping (Zwicker, 1961; Traunmüller, 1990) spanning 0 Hz to Nyquist with no artificial 16 kHz brickwall cutoff.
   - Analytical Absolute Threshold of Hearing (Terhardt, 1979) augmented with high-frequency air weighting (8–22 kHz), simultaneous basilar-membrane spreading functions, and temporal post-masking below 10 kHz (Zwicker, 1961/1967) with ultrasonic air bands unmasked.
   - Two-pass Lagrangian rate-allocation bisection targeting user-specified compression ratios (`targetRatio`).
   - Binaural spatial preservation combining phase-locked Mid/Side coding below 2.6 kHz (preserving Interaural Time Difference, Rayleigh 1907) with delta-coded Gram-Schmidt orthogonalized Mid-projection ($\alpha_b$) and orthogonal Side diffuse energy ($\|S_{\perp,b}\|$) above 2.6 kHz (preserving both Interaural Level Difference and Interaural Coherence).
   - In-domain MDCT band RMS conservation via baseband-folded coherent fine-structure restoration (no QMF filterbank and no MPEG SBR constructs).

5. **Entropy Coding & Dual-Level Solid Compression (`.qaa` + `.qaab`)**
   - rANS (Range Asymmetric Numeral Systems): Invented and dedicated to the public domain by Jarek Duda (2009, 2013), extended with 4-bucket and 8-bucket logarithmic Order-1 contexts (`mag_ctx8`).
   - Homogeneous sub-stream demultiplexing & Golomb-Rice split: Separates control headers (`meta`/`ctrl`), Golomb-Rice (1966/1979) quotients (`quot`), Base-3 quintet / Base-5 triplet packed micro-tuplets (`micro`), and uniform thermal remainder bits (`rem`).
   - Lazy sliding-window solid match coding: Classical Ziv-Lempel (LZ77, 1977) hash-chain match finder with 1-step lazy lookahead and a 3-slot repeat-offset stride LRU (`rep0`, `rep1`, `rep2`) across frame clusters (`.qaa`) and multi-track solid banks (`.qaab`).
   - Acoustic fingerprint TSP track ordering & shared envelope VQ: Normalized 32-band Bark spectral fingerprints ordered via deterministic greedy nearest-neighbor TSP within `(mode, channels, sample_rate)` groups, paired with classical Linde-Buzo-Gray (LBG, 1980) 256-entry vector quantization for `.qaab` banks.
