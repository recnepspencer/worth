//! Exact decimal text of an authored float literal.
//!
//! Float literals keep their exact decimal value until a typed context rounds
//! them once: Float64 and Float32 contexts round the decimal directly, and a
//! quantity literal rounds only after applying its exact unit scale.

/// `digits * 10^exponent`, normalized: `digits` has no leading or trailing
/// zeros, and zero is `("0", 0)`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct DecimalText {
    digits: Box<str>,
    exponent: i32,
}

impl DecimalText {
    /// Parses `d+[.d+][(e|E)[+-]d+]`. Returns `None` for malformed text or an
    /// exponent outside `i32`.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let (mantissa, exponent) = match text.find(['e', 'E']) {
            Some(at) => (&text[..at], parse_exponent(&text[at + 1..])?),
            None => (text, 0),
        };
        let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        let is_digits = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
        if whole.is_empty() || !is_digits(whole) || !is_digits(fraction) {
            return None;
        }
        if mantissa.contains('.') && fraction.is_empty() {
            return None;
        }
        let fraction_len = i64::try_from(fraction.len()).ok()?;
        let digits = format!("{whole}{fraction}");
        Self::normalized(&digits, exponent.checked_sub(fraction_len)?)
    }

    /// The exact decimal text of an integer literal.
    pub(crate) fn integer(value: u128) -> Self {
        if value == 0 {
            return Self {
                digits: "0".into(),
                exponent: 0,
            };
        }
        let (mut mantissa, mut exponent) = (value, 0_i32);
        while mantissa % 10 == 0 {
            mantissa /= 10;
            exponent += 1;
        }
        Self {
            digits: mantissa.to_string().into(),
            exponent,
        }
    }

    fn normalized(digits: &str, exponent: i64) -> Option<Self> {
        let significant = digits.trim_start_matches('0');
        if significant.is_empty() {
            return Some(Self {
                digits: "0".into(),
                exponent: 0,
            });
        }
        let trimmed = significant.trim_end_matches('0');
        let removed = i64::try_from(significant.len() - trimmed.len()).ok()?;
        let exponent = i32::try_from(exponent.checked_add(removed)?).ok()?;
        Some(Self {
            digits: trimmed.into(),
            exponent,
        })
    }

    pub(crate) fn digits(&self) -> &str {
        &self.digits
    }

    pub(crate) fn exponent(&self) -> i32 {
        self.exponent
    }

    /// Correctly rounded (nearest, ties to even); `None` when not finite.
    pub(crate) fn to_f64(&self) -> Option<f64> {
        let value: f64 = self.scientific().parse().ok()?;
        value.is_finite().then_some(value + 0.0)
    }

    /// Correctly rounded directly from the decimal, never through Float64.
    pub(crate) fn to_f32(&self) -> Option<f32> {
        let value: f32 = self.scientific().parse().ok()?;
        value.is_finite().then_some(value + 0.0)
    }

    fn scientific(&self) -> String {
        format!("{}e{}", self.digits, self.exponent)
    }
}

fn parse_exponent(text: &str) -> Option<i64> {
    let (negative, digits) = match text.as_bytes().first()? {
        b'+' => (false, &text[1..]),
        b'-' => (true, &text[1..]),
        _ => (false, text),
    };
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let digits = digits.trim_start_matches('0');
    // Exponents past this bound overflow the normalized `i32` exponent anyway.
    if digits.len() > 12 {
        return None;
    }
    let magnitude: i64 = if digits.is_empty() {
        0
    } else {
        digits.parse().ok()?
    };
    Some(if negative { -magnitude } else { magnitude })
}
