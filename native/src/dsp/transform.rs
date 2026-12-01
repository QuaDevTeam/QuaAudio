//! Cleanroom Lapped Orthogonal Cosine Transforms:
//! 1. Exact Reversible Integer MDCT (`IntMDCT`) via 3-shear Givens lifting with deterministic
//!    Q24 integer polynomial trigonometry (100% bit-exact across x86_64, ARM64, and WASM).
//! 2. Full-bandwidth Floating-Point Adaptive MDCT / IMDCT (`Long`, `LongToShort`, `ShortEight`,
//!    `ShortToLong`) satisfying exact Time-Domain Aliasing Cancellation (TDAC).

use std::f64::consts::PI;
use std::sync::OnceLock;

use crate::format::{FRAME_SAMPLES, SHORT_BLOCKS_PER_FRAME, SHORT_SAMPLES};

const LIFT_SHIFT: u32 = 24;
const LIFT_SCALE: i64 = 1 << LIFT_SHIFT;
const LIFT_HALF: i64 = 1 << (LIFT_SHIFT - 1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum WindowShape {
    Long = 0,
    LongToShort = 1,
    ShortEight = 2,
    ShortToLong = 3,
}

impl WindowShape {
    pub fn from_u8(v: u8) -> Self {
        match v & 3 {
            0 => Self::Long,
            1 => Self::LongToShort,
            2 => Self::ShortEight,
            _ => Self::ShortToLong,
        }
    }
}

/// Deterministic Givens 3-shear lifting parameters for an angle `theta`.
/// Factors `R(theta) = R(theta_reduced) * Flip` where `theta_reduced in [-pi/2, pi/2]`
/// so `|s1| <= 1` and `|s2| <= 1`.
#[derive(Clone, Copy, Debug)]
pub struct LiftingRotor {
    pub flip: bool,
    pub s1_q24: i64,
    pub s2_q24: i64,
}

impl LiftingRotor {
    /// Compute deterministic Q24 shear constants using pure Taylor series in integer-rounded i128/f64
    /// (seeded strictly from fixed-point integer ratios so all IEEE-754 targets yield identical Q24 ints).
    pub fn from_pi_ratio(numer: i64, denom: i64) -> Self {
        // Normalize numer / denom * pi into (-1, 1] * pi
        let two_d = 2 * denom;
        let mut rem = numer % two_d;
        if rem > denom {
            rem -= two_d;
        } else if rem <= -denom {
            rem += two_d;
        }
        // Quadrant reduction into [-denom/2, denom/2] * (pi / denom)
        let mut flip = false;
        if 2 * rem > denom {
            rem -= denom;
            flip = true;
        } else if 2 * rem < -denom {
            rem += denom;
            flip = true;
        }

        // Pure integer fixed-point Q48 evaluation of sin(x) and cos(x) for |x| <= pi/2
        // PI in Q48: round(pi * 2^48) = 884279719003555
        const PI_Q48: i128 = 884_279_719_003_555;
        const ONE_Q48: i128 = 1i128 << 48;
        let x_q48: i128 = (PI_Q48 * (rem as i128)) / (denom as i128);

        #[inline]
        fn mul_q48(a: i128, b: i128) -> i128 {
            (a * b + (1i128 << 47)) >> 48
        }

        let x2 = mul_q48(x_q48, x_q48);
        let x3 = mul_q48(x2, x_q48);
        let x4 = mul_q48(x2, x2);
        let x5 = mul_q48(x4, x_q48);
        let x6 = mul_q48(x4, x2);
        let x7 = mul_q48(x6, x_q48);
        let x8 = mul_q48(x4, x4);
        let x9 = mul_q48(x8, x_q48);
        let x10 = mul_q48(x8, x2);
        let x11 = mul_q48(x10, x_q48);

        let sin_q48 = x_q48 - x3 / 6 + x5 / 120 - x7 / 5040 + x9 / 362_880 - x11 / 39_916_800;
        let cos_q48 = ONE_Q48 - x2 / 2 + x4 / 24 - x6 / 720 + x8 / 40_320 - x10 / 3_628_800;

        // tan(x / 2) = sin(x) / (1 + cos(x)); s1 = (cos(x) - 1) / sin(x) = -sin(x) / (1 + cos(x))
        let denom_tan = ONE_Q48 + cos_q48;
        let s1_q48 = if denom_tan == 0 {
            0
        } else {
            -(sin_q48 << 48) / denom_tan
        };
        let s2_q48 = sin_q48;

        let s1_q24 = (((s1_q48 + (1i128 << 23)) >> 24) as i64).clamp(-LIFT_SCALE, LIFT_SCALE);
        let s2_q24 = (((s2_q48 + (1i128 << 23)) >> 24) as i64).clamp(-LIFT_SCALE, LIFT_SCALE);

        Self {
            flip,
            s1_q24,
            s2_q24,
        }
    }

    #[inline]
    pub fn forward(self, x: &mut i32, y: &mut i32) {
        let mut xi = *x as i64;
        let mut yi = *y as i64;
        if self.flip {
            xi = -xi;
            yi = -yi;
        }
        xi += (self.s1_q24 * yi + LIFT_HALF) >> LIFT_SHIFT;
        yi += (self.s2_q24 * xi + LIFT_HALF) >> LIFT_SHIFT;
        xi += (self.s1_q24 * yi + LIFT_HALF) >> LIFT_SHIFT;
        *x = xi as i32;
        *y = yi as i32;
    }

    #[inline]
    pub fn inverse(self, x: &mut i32, y: &mut i32) {
        let mut xi = *x as i64;
        let mut yi = *y as i64;
        xi -= (self.s1_q24 * yi + LIFT_HALF) >> LIFT_SHIFT;
        yi -= (self.s2_q24 * xi + LIFT_HALF) >> LIFT_SHIFT;
        xi -= (self.s1_q24 * yi + LIFT_HALF) >> LIFT_SHIFT;
        if self.flip {
            xi = -xi;
            yi = -yi;
        }
        *x = xi as i32;
        *y = yi as i32;
    }
}

struct IntDct4Tables {
    n: usize,
    m: usize,
    bitrev: Vec<usize>,
    pre: Vec<LiftingRotor>,
    post: Vec<LiftingRotor>,
    fft_twiddles: Vec<LiftingRotor>,
    butterfly_pi4: LiftingRotor,
    window: Vec<LiftingRotor>,
}

impl IntDct4Tables {
    fn new(n: usize) -> Self {
        assert!(n >= 4 && n.is_power_of_two());
        let m = n / 2;
        let bits = m.trailing_zeros();
        let bitrev = (0..m)
            .map(|i| i.reverse_bits() >> (usize::BITS - bits))
            .collect();

        // Pre-twiddle: phi_k = pi * (k + 1/4) / (2 * M) = pi * (4*k + 1) / (8 * M)
        let pre = (0..m)
            .map(|k| LiftingRotor::from_pi_ratio((4 * k + 1) as i64, (8 * m) as i64))
            .collect();

        // Post-twiddle: psi_r = pi * r / (2 * M)
        let post = (0..m)
            .map(|r| LiftingRotor::from_pi_ratio(r as i64, (2 * m) as i64))
            .collect();

        // Radix-2 FFT twiddles for +i * 2 * pi * j / len = pi * (2 * j) / half
        let mut fft_twiddles = Vec::with_capacity(m);
        let mut half = 1usize;
        while half < m {
            for j in 0..half {
                fft_twiddles.push(LiftingRotor::from_pi_ratio(
                    (2 * j) as i64,
                    (2 * half) as i64,
                ));
            }
            half *= 2;
        }

        // Unitary radix-2 butterfly: (a + b)/sqrt(2), (a - b)/sqrt(2)
        // First negate b' = -b, then rotate (a, b') by -pi/4 => (a*cos + b*sin, -a*sin - b*cos),
        // wait: R(-pi/4) * [a, b]^T = [(a + b)/sqrt(2), (-a + b)/sqrt(2)], negate second -> (a - b)/sqrt(2)!
        let butterfly_pi4 = LiftingRotor::from_pi_ratio(-1, 4);

        // Sine window angle alpha_q = pi * (q + 1/2) / (2 * N) = pi * (2*q + 1) / (4 * N)
        let window = (0..m)
            .map(|q| LiftingRotor::from_pi_ratio((2 * q + 1) as i64, (4 * n) as i64))
            .collect();

        Self {
            n,
            m,
            bitrev,
            pre,
            post,
            fft_twiddles,
            butterfly_pi4,
            window,
        }
    }

    /// Exact reversible integer DCT-IV of length `n`.
    fn forward_dct4(&self, buf: &mut [i32]) {
        debug_assert_eq!(buf.len(), self.n);
        let m = self.m;
        let mut re = vec![0i32; m];
        let mut im = vec![0i32; m];

        // 1. Pack (x[2k], -x[N - 1 - 2k]) and apply pre-rotation
        for k in 0..m {
            let mut u = buf[2 * k];
            let mut v = -buf[self.n - 1 - 2 * k];
            self.pre[k].forward(&mut u, &mut v);
            re[k] = u;
            im[k] = v;
        }

        // 2. Bit-reversal permutation
        for i in 0..m {
            let j = self.bitrev[i];
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }

        // 3. Unitary Radix-2 FFT stages (+i * 2 * pi * j * k / M)
        let mut half = 1usize;
        let mut tw_base = 0usize;
        while half < m {
            let step = half * 2;
            for base in (0..m).step_by(step) {
                for j in 0..half {
                    let i0 = base + j;
                    let i1 = i0 + half;
                    if j > 0 {
                        let mut u1 = re[i1];
                        let mut v1 = im[i1];
                        self.fft_twiddles[tw_base + j].forward(&mut u1, &mut v1);
                        re[i1] = u1;
                        im[i1] = v1;
                    }
                    // Butterfly: R(-pi/4) on (a, b) -> ((a+b)/sqrt(2), (-a+b)/sqrt(2)), then negate second
                    let mut r0 = re[i0];
                    let mut r1 = re[i1];
                    self.butterfly_pi4.forward(&mut r0, &mut r1);
                    re[i0] = r0;
                    re[i1] = -r1;

                    let mut m0 = im[i0];
                    let mut m1 = im[i1];
                    self.butterfly_pi4.forward(&mut m0, &mut m1);
                    im[i0] = m0;
                    im[i1] = -m1;
                }
            }
            tw_base += half;
            half = step;
        }

        // 4. Post-rotation and unpack
        for r in 0..m {
            let mut u = re[r];
            let mut v = im[r];
            self.post[r].forward(&mut u, &mut v);
            buf[2 * r] = u;
            buf[self.n - 1 - 2 * r] = v;
        }
    }

    /// Exact integer inverse of `forward_dct4` (reverses every lifting step in exact reverse order).
    fn inverse_dct4(&self, buf: &mut [i32]) {
        debug_assert_eq!(buf.len(), self.n);
        let m = self.m;
        let mut re = vec![0i32; m];
        let mut im = vec![0i32; m];

        // Reverse step 4
        for r in 0..m {
            let mut u = buf[2 * r];
            let mut v = buf[self.n - 1 - 2 * r];
            self.post[r].inverse(&mut u, &mut v);
            re[r] = u;
            im[r] = v;
        }

        // Reverse step 3: stages from half = m/2 down to 1
        let mut half = m / 2;
        let mut tw_base = self.fft_twiddles.len();
        while half >= 1 {
            tw_base -= half;
            let step = half * 2;
            for base in (0..m).step_by(step) {
                for j in 0..half {
                    let i0 = base + j;
                    let i1 = i0 + half;

                    let mut m0 = im[i0];
                    let mut m1 = -im[i1];
                    self.butterfly_pi4.inverse(&mut m0, &mut m1);
                    im[i0] = m0;
                    im[i1] = m1;

                    let mut r0 = re[i0];
                    let mut r1 = -re[i1];
                    self.butterfly_pi4.inverse(&mut r0, &mut r1);
                    re[i0] = r0;
                    re[i1] = r1;

                    if j > 0 {
                        let mut u1 = re[i1];
                        let mut v1 = im[i1];
                        self.fft_twiddles[tw_base + j].inverse(&mut u1, &mut v1);
                        re[i1] = u1;
                        im[i1] = v1;
                    }
                }
            }
            if half == 1 {
                break;
            }
            half /= 2;
        }

        // Reverse step 2: bit-reversal is an involution
        for i in 0..m {
            let j = self.bitrev[i];
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }

        // Reverse step 1
        for k in 0..m {
            let mut u = re[k];
            let mut v = im[k];
            self.pre[k].inverse(&mut u, &mut v);
            buf[2 * k] = u;
            buf[self.n - 1 - 2 * k] = -v;
        }
    }
}

fn int_tables_long() -> &'static IntDct4Tables {
    static LONG: OnceLock<IntDct4Tables> = OnceLock::new();
    LONG.get_or_init(|| IntDct4Tables::new(FRAME_SAMPLES))
}

fn int_tables_short() -> &'static IntDct4Tables {
    static SHORT: OnceLock<IntDct4Tables> = OnceLock::new();
    SHORT.get_or_init(|| IntDct4Tables::new(SHORT_SAMPLES))
}

/// Forward exact reversible Lapped IntMDCT over a cluster of `k * FRAME_SAMPLES` samples.
/// Non-expansive (`samples.len()` integers in -> `samples.len()` spectral bins out) using
/// lapped Givens window folding across adjacent frames and reflected cluster boundaries.
pub fn int_mdct_cluster_forward(samples: &mut [i32], short_flags: &[bool]) {
    let n = FRAME_SAMPLES;
    let half = n / 2;
    let num_frames = samples.len() / n;
    debug_assert_eq!(samples.len(), num_frames * n);
    debug_assert_eq!(short_flags.len(), num_frames);
    if num_frames == 0 {
        return;
    }

    let tbl_long = int_tables_long();
    let tbl_short = int_tables_short();

    // 1. Intra-block Princen-Bradley window Givens folding on each N-sample block:
    // [top[q], bot[q]] = R(alpha_q) * [B[q], -B[N - 1 - q]]
    // where top[q] = -f_{m-1}[half - 1 - q], bot[q] = f_m[half + q]
    let mut tops = vec![0i32; num_frames * half];
    let mut bots = vec![0i32; num_frames * half];
    for m in 0..num_frames {
        let base = m * n;
        for q in 0..half {
            let mut x = samples[base + q];
            let mut y = -samples[base + n - 1 - q];
            tbl_long.window[q].forward(&mut x, &mut y);
            tops[m * half + q] = x;
            bots[m * half + q] = y;
        }
    }

    // 2. Lapped half-block shift (with orthogonal boundary closure for m = num_frames - 1)
    for m in 0..num_frames {
        let base = m * n;
        for q in 0..half {
            samples[base + half + q] = bots[m * half + q];
        }
        if m + 1 < num_frames {
            for q in 0..half {
                samples[base + half - 1 - q] = -tops[(m + 1) * half + q];
            }
        } else {
            // Close the ring cleanly with tops[0] so every sample is paired 1-to-1 with zero expansion!
            for q in 0..half {
                samples[base + half - 1 - q] = -tops[q];
            }
        }
    }

    // 3. Transform each folded frame with Long (1024) or 8xShort (128) reversible IntDCT-IV
    for m in 0..num_frames {
        let frame = &mut samples[m * n..(m + 1) * n];
        if short_flags[m] {
            for sb in 0..SHORT_BLOCKS_PER_FRAME {
                tbl_short.forward_dct4(&mut frame[sb * SHORT_SAMPLES..(sb + 1) * SHORT_SAMPLES]);
            }
        } else {
            tbl_long.forward_dct4(frame);
        }
    }
}

/// Exact bit-for-bit inverse of `int_mdct_cluster_forward`.
pub fn int_mdct_cluster_inverse(coeffs: &mut [i32], short_flags: &[bool]) {
    let n = FRAME_SAMPLES;
    let half = n / 2;
    let num_frames = coeffs.len() / n;
    debug_assert_eq!(coeffs.len(), num_frames * n);
    debug_assert_eq!(short_flags.len(), num_frames);
    if num_frames == 0 {
        return;
    }

    let tbl_long = int_tables_long();
    let tbl_short = int_tables_short();

    // 1. Inverse IntDCT-IV per frame
    for m in 0..num_frames {
        let frame = &mut coeffs[m * n..(m + 1) * n];
        if short_flags[m] {
            for sb in 0..SHORT_BLOCKS_PER_FRAME {
                tbl_short.inverse_dct4(&mut frame[sb * SHORT_SAMPLES..(sb + 1) * SHORT_SAMPLES]);
            }
        } else {
            tbl_long.inverse_dct4(frame);
        }
    }

    // 2. Undo lapped half-block shift
    let mut tops = vec![0i32; num_frames * half];
    let mut bots = vec![0i32; num_frames * half];
    for m in 0..num_frames {
        let base = m * n;
        for q in 0..half {
            bots[m * half + q] = coeffs[base + half + q];
        }
        if m + 1 < num_frames {
            for q in 0..half {
                tops[(m + 1) * half + q] = -coeffs[base + half - 1 - q];
            }
        } else {
            for q in 0..half {
                tops[q] = -coeffs[base + half - 1 - q];
            }
        }
    }

    // 3. Undo intra-block Givens window folding
    for m in 0..num_frames {
        let base = m * n;
        for q in 0..half {
            let mut x = tops[m * half + q];
            let mut y = bots[m * half + q];
            tbl_long.window[q].inverse(&mut x, &mut y);
            coeffs[base + q] = x;
            coeffs[base + n - 1 - q] = -y;
        }
    }
}

// ============================================================================
// Floating-Point Adaptive MDCT / IMDCT (for Perceptual Spatial VBR Mode)
// ============================================================================

struct FloatDct4Tables {
    n: usize,
    m: usize,
    bitrev: Vec<usize>,
    pre_cos: Vec<f32>,
    pre_sin: Vec<f32>,
    post_cos: Vec<f32>,
    post_sin: Vec<f32>,
    fft_cos: Vec<f32>,
    fft_sin: Vec<f32>,
    norm: f32,
}

impl FloatDct4Tables {
    fn new(n: usize) -> Self {
        let m = n / 2;
        let bits = m.trailing_zeros();
        let bitrev = (0..m)
            .map(|i| i.reverse_bits() >> (usize::BITS - bits))
            .collect();

        let mut pre_cos = Vec::with_capacity(m);
        let mut pre_sin = Vec::with_capacity(m);
        for k in 0..m {
            let phi = PI * (k as f64 + 0.25) / (2.0 * m as f64);
            pre_cos.push(phi.cos() as f32);
            pre_sin.push(phi.sin() as f32);
        }

        let mut post_cos = Vec::with_capacity(m);
        let mut post_sin = Vec::with_capacity(m);
        for r in 0..m {
            let psi = PI * (r as f64) / (2.0 * m as f64);
            post_cos.push(psi.cos() as f32);
            post_sin.push(psi.sin() as f32);
        }

        let mut fft_cos = Vec::with_capacity(m);
        let mut fft_sin = Vec::with_capacity(m);
        let mut half = 1usize;
        while half < m {
            for j in 0..half {
                let theta = PI * (j as f64) / (half as f64);
                fft_cos.push(theta.cos() as f32);
                fft_sin.push(theta.sin() as f32);
            }
            half *= 2;
        }

        Self {
            n,
            m,
            bitrev,
            pre_cos,
            pre_sin,
            post_cos,
            post_sin,
            fft_cos,
            fft_sin,
            norm: (1.0 / (m as f64).sqrt()) as f32,
        }
    }

    /// Orthonormal self-inverse DCT-IV (`DCT4(DCT4(x)) == x`).
    fn dct4(&self, buf: &mut [f32]) {
        debug_assert_eq!(buf.len(), self.n);
        let m = self.m;
        let mut re = vec![0.0f32; m];
        let mut im = vec![0.0f32; m];

        for k in 0..m {
            let a = buf[2 * k];
            let b = -buf[self.n - 1 - 2 * k];
            let c = self.pre_cos[k];
            let s = self.pre_sin[k];
            re[k] = a * c - b * s;
            im[k] = a * s + b * c;
        }

        for i in 0..m {
            let j = self.bitrev[i];
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }

        let mut half = 1usize;
        let mut tw = 0usize;
        while half < m {
            let step = half * 2;
            for base in (0..m).step_by(step) {
                for j in 0..half {
                    let i0 = base + j;
                    let i1 = i0 + half;
                    let c = self.fft_cos[tw + j];
                    let s = self.fft_sin[tw + j];
                    let tr = re[i1] * c - im[i1] * s;
                    let ti = re[i1] * s + im[i1] * c;
                    let r0 = re[i0];
                    let m0 = im[i0];
                    re[i0] = r0 + tr;
                    im[i0] = m0 + ti;
                    re[i1] = r0 - tr;
                    im[i1] = m0 - ti;
                }
            }
            tw += half;
            half = step;
        }

        let scale = self.norm;
        for r in 0..m {
            let u = re[r] * scale;
            let v = im[r] * scale;
            let c = self.post_cos[r];
            let s = self.post_sin[r];
            buf[2 * r] = u * c - v * s;
            buf[self.n - 1 - 2 * r] = u * s + v * c;
        }
    }
}

struct FloatMdctWindows {
    long: Vec<f32>,
    short: Vec<f32>,
    long_to_short: Vec<f32>,
    short_to_long: Vec<f32>,
    dct_long: FloatDct4Tables,
    dct_short: FloatDct4Tables,
}

impl FloatMdctWindows {
    fn new() -> Self {
        let n = FRAME_SAMPLES;
        let ns = SHORT_SAMPLES;

        // Smooth Princen-Bradley sine-squared window: sin(pi/2 * sin^2(pi*(i+0.5)/(2*L)))
        // Gives steeper sidelobe suppression (-55dB+) than plain sine window for cleaner HF!
        let pb_slope = |len: usize| -> Vec<f32> {
            (0..2 * len)
                .map(|i| {
                    let t = PI * (i as f64 + 0.5) / (2.0 * len as f64);
                    let s = t.sin();
                    (0.5 * PI * s * s).sin() as f32
                })
                .collect()
        };

        let long = pb_slope(n);
        let short = pb_slope(ns);

        // LongToShort (2048):
        // [0..1024]: long left slope
        // [1024..1472]: 1.0
        // [1472..1600]: short right slope (short[128..256])
        // [1600..2048]: 0.0
        let short_offset = n / 2 - ns / 2; // 448
        let mut long_to_short = vec![0.0f32; 2 * n];
        long_to_short[0..n].copy_from_slice(&long[0..n]);
        for v in &mut long_to_short[n..n + short_offset] {
            *v = 1.0;
        }
        long_to_short[n + short_offset..n + short_offset + ns].copy_from_slice(&short[ns..2 * ns]);

        // ShortToLong (2048):
        // [0..448]: 0.0
        // [448..576]: short left slope (short[0..128])
        // [576..1024]: 1.0
        // [1024..2048]: long right slope
        let mut short_to_long = vec![0.0f32; 2 * n];
        short_to_long[short_offset..short_offset + ns].copy_from_slice(&short[0..ns]);
        for v in &mut short_to_long[short_offset + ns..n] {
            *v = 1.0;
        }
        short_to_long[n..2 * n].copy_from_slice(&long[n..2 * n]);

        Self {
            long,
            short,
            long_to_short,
            short_to_long,
            dct_long: FloatDct4Tables::new(n),
            dct_short: FloatDct4Tables::new(ns),
        }
    }
}

fn float_mdct_ctx() -> &'static FloatMdctWindows {
    static CTX: OnceLock<FloatMdctWindows> = OnceLock::new();
    CTX.get_or_init(FloatMdctWindows::new)
}

fn mdct_single(windowed_slice: &[f32], win: &[f32], dct: &FloatDct4Tables, out: &mut [f32]) {
    let n = dct.n;
    let half = n / 2;
    for p in 0..half {
        let u_a = windowed_slice[3 * half - 1 - p] * win[3 * half - 1 - p];
        let u_b = windowed_slice[3 * half + p] * win[3 * half + p];
        out[p] = -u_a - u_b;
    }
    for q in 0..half {
        let u_c = windowed_slice[q] * win[q];
        let u_d = windowed_slice[n - 1 - q] * win[n - 1 - q];
        out[half + q] = u_c - u_d;
    }
    dct.dct4(out);
}

fn imdct_overlap_add_single(
    spec: &[f32],
    win: &[f32],
    dct: &FloatDct4Tables,
    ola_slice: &mut [f32],
) {
    let n = dct.n;
    let half = n / 2;
    let mut f = spec.to_vec();
    dct.dct4(&mut f);

    for q in 0..half {
        let v = f[half + q];
        ola_slice[q] += v * win[q];
        ola_slice[n - 1 - q] -= v * win[n - 1 - q];
    }
    for p in 0..half {
        let v = -f[p];
        ola_slice[3 * half - 1 - p] += v * win[3 * half - 1 - p];
        ola_slice[3 * half + p] += v * win[3 * half + p];
    }
}

/// Forward floating-point MDCT for a 2048-sample frame (`pcm_2048`) producing 1024 coefficients.
/// In `ShortEight` mode, outputs 8 contiguous 128-bin short spectra (`out_1024[sb*128..(sb+1)*128]`).
pub fn float_mdct_frame(pcm_2048: &[f32], shape: WindowShape, out_1024: &mut [f32]) {
    debug_assert_eq!(pcm_2048.len(), 2 * FRAME_SAMPLES);
    debug_assert_eq!(out_1024.len(), FRAME_SAMPLES);
    let ctx = float_mdct_ctx();
    match shape {
        WindowShape::Long => mdct_single(pcm_2048, &ctx.long, &ctx.dct_long, out_1024),
        WindowShape::LongToShort => {
            mdct_single(pcm_2048, &ctx.long_to_short, &ctx.dct_long, out_1024)
        }
        WindowShape::ShortToLong => {
            mdct_single(pcm_2048, &ctx.short_to_long, &ctx.dct_long, out_1024)
        }
        WindowShape::ShortEight => {
            let offset = FRAME_SAMPLES / 2 - SHORT_SAMPLES / 2; // 448
            for sb in 0..SHORT_BLOCKS_PER_FRAME {
                let start = offset + sb * SHORT_SAMPLES;
                mdct_single(
                    &pcm_2048[start..start + 2 * SHORT_SAMPLES],
                    &ctx.short,
                    &ctx.dct_short,
                    &mut out_1024[sb * SHORT_SAMPLES..(sb + 1) * SHORT_SAMPLES],
                );
            }
        }
    }
}

/// Inverse floating-point IMDCT + overlap-add into a 2048-sample accumulator slice.
pub fn float_imdct_overlap_add(spec_1024: &[f32], shape: WindowShape, ola_2048: &mut [f32]) {
    debug_assert_eq!(spec_1024.len(), FRAME_SAMPLES);
    debug_assert_eq!(ola_2048.len(), 2 * FRAME_SAMPLES);
    let ctx = float_mdct_ctx();
    match shape {
        WindowShape::Long => {
            imdct_overlap_add_single(spec_1024, &ctx.long, &ctx.dct_long, ola_2048)
        }
        WindowShape::LongToShort => {
            imdct_overlap_add_single(spec_1024, &ctx.long_to_short, &ctx.dct_long, ola_2048)
        }
        WindowShape::ShortToLong => {
            imdct_overlap_add_single(spec_1024, &ctx.short_to_long, &ctx.dct_long, ola_2048)
        }
        WindowShape::ShortEight => {
            let offset = FRAME_SAMPLES / 2 - SHORT_SAMPLES / 2;
            for sb in 0..SHORT_BLOCKS_PER_FRAME {
                let start = offset + sb * SHORT_SAMPLES;
                imdct_overlap_add_single(
                    &spec_1024[sb * SHORT_SAMPLES..(sb + 1) * SHORT_SAMPLES],
                    &ctx.short,
                    &ctx.dct_short,
                    &mut ola_2048[start..start + 2 * SHORT_SAMPLES],
                );
            }
        }
    }
}
