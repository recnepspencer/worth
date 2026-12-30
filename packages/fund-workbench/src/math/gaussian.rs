//! Standard normals that are the same bits on every machine.
//!
//! `f64::ln`, `sin` and `cos` may differ between platforms, Rust versions and
//! even calls, so the Box-Muller transform here uses its own, built from
//! operations IEEE 754 rounds exactly one way. The polynomial coefficients are
//! those of FreeBSD msun's `__ieee754_log`, `__kernel_sin` and `__kernel_cos`.
use std::f64::consts::{FRAC_PI_2, SQRT_2};

use super::number::f64_from_u64;

const TWO_POW_MINUS_51: f64 = 1.0 / 2_251_799_813_685_248.0;
const TWO_POW_MINUS_53: f64 = 1.0 / 9_007_199_254_740_992.0;
/// The increment of SplitMix64's counter.
const GAMMA: u64 = 0x9e37_79b9_7f4a_7c15;
/// Draws set aside for each path: one for each of the `MAX_FACTORS` normals.
/// The stride is fixed, so adding a factor leaves the other factors' draws
/// as they were.
const DRAWS_PER_PATH: u64 = 32;
const _: () = assert!(DRAWS_PER_PATH == 32 && super::MAX_FACTORS == 32);

/// The normals of any path, without drawing the paths before it.
#[derive(Clone, Copy, Debug)]
pub(super) struct NormalStream {
    seed: u64,
}

impl NormalStream {
    pub(super) fn new(seed: u64) -> Self {
        Self { seed }
    }

    /// Fill `normals`, at most `DRAWS_PER_PATH` of them, with those of `path`.
    pub(super) fn fill(self, path: u32, normals: &mut [f64]) {
        let first_draw = u64::from(path) * DRAWS_PER_PATH;
        let mut state = self.seed.wrapping_add(GAMMA.wrapping_mul(first_draw));
        for pair in normals.chunks_mut(2) {
            let radius_draw = next_draw(&mut state);
            let angle_draw = next_draw(&mut state);
            for (normal, value) in pair.iter_mut().zip(box_muller(radius_draw, angle_draw)) {
                *normal = value;
            }
        }
    }
}

/// SplitMix64 (Steele, Lea and Flood, 2014).
fn next_draw(state: &mut u64) -> u64 {
    *state = state.wrapping_add(GAMMA);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Two independent standard normals from the top 53 bits of two draws.
fn box_muller(radius_draw: u64, angle_draw: u64) -> [f64; 2] {
    // In (0, 1], so the logarithm is finite.
    let uniform = f64_from_u64((radius_draw >> 11) + 1) * TWO_POW_MINUS_53;
    let radius = (-2.0 * ln(uniform)).sqrt();
    // The top two bits choose a quarter turn; the next 51 place it inside.
    let within = f64_from_u64((angle_draw >> 11) & ((1 << 51) - 1)) * TWO_POW_MINUS_51;
    let (sin, cos) = sin_cos_quarter(within);
    let (sin, cos) = match angle_draw >> 62 {
        0 => (sin, cos),
        1 => (cos, -sin),
        2 => (-sin, -cos),
        _ => (-cos, sin),
    };
    [radius * cos, radius * sin]
}

/// The natural logarithm of a normal number in `(0, 1]`.
fn ln(x: f64) -> f64 {
    const LN_2_HIGH: f64 = 0.6931471803691238;
    const LN_2_LOW: f64 = 1.9082149292705877e-10;
    // x = 2^-halvings * mantissa, with the mantissa near one.
    let bits = x.to_bits();
    let mut halvings = f64_from_u64(1023 - (bits >> 52));
    let mut mantissa = f64::from_bits((bits & ((1 << 52) - 1)) | (1023 << 52));
    if mantissa > SQRT_2 {
        mantissa *= 0.5;
        halvings -= 1.0;
    }
    let f = mantissa - 1.0;
    let s = f / (2.0 + f);
    let z = s * s;
    let series = z * polynomial(
        z,
        [
            0.6666666666666735,
            0.3999999999940942,
            0.2857142874366239,
            0.22222198432149784,
            0.1818357216161805,
            0.15313837699209373,
            0.14798198605116586,
        ],
    );
    let half_square = 0.5 * f * f;
    let correction = s * (half_square + series) - halvings * LN_2_LOW;
    -halvings * LN_2_HIGH - ((half_square - correction) - f)
}

/// The sine and cosine of `within` of a quarter turn, for `within` in `[0, 1)`.
fn sin_cos_quarter(within: f64) -> (f64, f64) {
    // The polynomials hold to an eighth of a turn; past it, reflect.
    if within <= 0.5 {
        let x = within * FRAC_PI_2;
        (sin_eighth(x), cos_eighth(x))
    } else {
        let x = (1.0 - within) * FRAC_PI_2;
        (cos_eighth(x), sin_eighth(x))
    }
}

fn sin_eighth(x: f64) -> f64 {
    let z = x * x;
    x + x
        * z
        * polynomial(
            z,
            [
                -0.16666666666666632,
                0.00833333333332249,
                -0.0001984126982985795,
                2.7557313707070068e-06,
                -2.5050760253406863e-08,
                1.58969099521155e-10,
            ],
        )
}

fn cos_eighth(x: f64) -> f64 {
    let z = x * x;
    let tail = polynomial(
        z,
        [
            0.0416666666666666,
            -0.001388888888887411,
            2.480158728947673e-05,
            -2.7557314351390663e-07,
            2.087572321298175e-09,
            -1.1359647557788195e-11,
        ],
    );
    1.0 - (0.5 * z - z * z * tail)
}

/// The polynomial with these coefficients, constant first, by Horner's rule.
fn polynomial<const N: usize>(x: f64, coefficients: [f64; N]) -> f64 {
    coefficients.iter().rev().fold(0.0, |sum, c| sum * x + c)
}
