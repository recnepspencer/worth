//! Exact narrowing of a binary64 to the binary32 holding the same value.

/// The `f32` equal to `wide`, or `None` when no binary32 holds that value.
/// NaN narrows to NaN and infinities and zeros keep their sign.
pub(super) fn exact_binary32(wide: f64) -> Option<f32> {
    if wide.is_nan() {
        return Some(f32::NAN);
    }
    let negative = wide.is_sign_negative();
    if wide.is_infinite() {
        return Some(if negative {
            f32::NEG_INFINITY
        } else {
            f32::INFINITY
        });
    }
    if wide == 0.0 {
        return Some(if negative { -0.0 } else { 0.0 });
    }
    let sign = if negative { 1 << 31 } else { 0 };
    let bits = wide.to_bits();
    let biased = i32::from(biased_exponent(bits));
    if biased == 0 {
        // A binary64 subnormal is below every nonzero binary32.
        return None;
    }
    let exponent = biased - 1023;
    // The value is `significand * 2^(exponent - 52)`.
    let significand = (bits & ((1 << 52) - 1)) | (1 << 52);
    if (-126..=127).contains(&exponent) {
        let mantissa = u32::try_from(exact_shift(significand, 29)? & 0x7f_ffff).ok()?;
        let biased32 = u32::try_from(exponent + 127).ok()?;
        return Some(f32::from_bits(sign | (biased32 << 23) | mantissa));
    }
    if (-149..=-127).contains(&exponent) {
        // A binary32 subnormal is `fraction * 2^-149`.
        let shift = u32::try_from(-(exponent + 97)).ok()?;
        let fraction = u32::try_from(exact_shift(significand, shift)?).ok()?;
        return Some(f32::from_bits(sign | fraction));
    }
    None
}

/// `value >> shift`, when the shift drops only zero bits.
fn exact_shift(value: u64, shift: u32) -> Option<u64> {
    (value & ((1 << shift) - 1) == 0).then_some(value >> shift)
}

/// The 11-bit biased exponent field of a binary64's `bits`.
fn biased_exponent(bits: u64) -> u16 {
    let [low, high, ..] = ((bits >> 52) & 0x7ff).to_le_bytes();
    u16::from_le_bytes([low, high])
}
