//! String and Bytes builtins: scalar counts, scalar slices, containment, and
//! affixes, exact or ASCII case-insensitive, each charge one work unit per
//! 8-byte word they inspect, and a copied slice pays for its words before
//! the copy.

use super::text::{ByteComparison, Matcher, ScalarCount, ScalarRange, WORD};
use crate::error::{Error, ExpressionResult};
use crate::width::usize_to_u64;

use super::cost::words;
use super::invariant::Established;
use super::meter::EvaluationMeter;
use super::value::{ExpressionValue, Repr};

/// The bytes of a String or Bytes value.
fn bytes(value: &ExpressionValue) -> ExpressionResult<&[u8]> {
    if let Repr::String(text) = &value.0 {
        return Ok(text.as_bytes());
    }
    let Repr::Bytes(bytes) = &value.0 else {
        return Err(Error::invariant("admission scans only String and Bytes"));
    };
    Ok(bytes)
}

/// `length(string)`: Unicode scalars, one charged word at a time.
pub(super) fn count(
    text: &ExpressionValue,
    meter: &mut EvaluationMeter,
) -> ExpressionResult<ExpressionValue> {
    let mut count = ScalarCount::default();
    loop {
        meter.work(1)?;
        if let Some(scalars) = count.step(bytes(text)?) {
            return Ok(ExpressionValue::integer(scalars));
        }
    }
}

/// `slice(string, low, high)`: finds the scalar range's bytes, then copies
/// them; `None` when the bounds select no slice.
pub(super) fn range(
    text: ExpressionValue,
    low: i128,
    high: i128,
    meter: &mut EvaluationMeter,
) -> ExpressionResult<ExpressionValue> {
    let Some(mut range) = ScalarRange::new(low, high) else {
        return Ok(ExpressionValue::none());
    };
    loop {
        meter.work(1)?;
        match range.step(bytes(&text)?) {
            None => {}
            Some(None) => return Ok(ExpressionValue::none()),
            Some(Some((start, end))) => return copy(&text, start, end, meter),
        }
    }
}

/// Bytes `[start, end)` of `source`, which the caller has bounds-checked,
/// paid for by the word before the copy.
pub(super) fn copy(
    source: &ExpressionValue,
    start: usize,
    end: usize,
    meter: &mut EvaluationMeter,
) -> ExpressionResult<ExpressionValue> {
    let length = usize_to_u64(end - start);
    meter.work(words(length))?;
    meter.allocate(length + 16)?;
    meter.copied(length);
    const FOUND: &str = "a found slice lies on scalar boundaries of its source";
    let slice = if let Repr::String(text) = &source.0 {
        ExpressionValue::string(text.get(start..end).established(FOUND)?)
    } else {
        ExpressionValue::bytes(bytes(source)?.get(start..end).established(FOUND)?)
    };
    meter.allocate(16)?;
    Ok(ExpressionValue::some(slice))
}

/// Containment: the needle's failure table is allocated before the scan.
pub(super) fn contains(
    haystack: &ExpressionValue,
    needle: &ExpressionValue,
    comparison: ByteComparison,
    meter: &mut EvaluationMeter,
) -> ExpressionResult<ExpressionValue> {
    meter.allocate(Matcher::table_bytes(bytes(needle)?))?;
    let mut matcher = Matcher::new(bytes(needle)?, comparison);
    loop {
        meter.work(1)?;
        if let Some(contained) = matcher.step(bytes(haystack)?, bytes(needle)?)? {
            return Ok(ExpressionValue::bool(contained));
        }
    }
}

/// A prefix or suffix test, one charged word of the affix at a time.
pub(super) fn affix(
    text: &ExpressionValue,
    affix: &ExpressionValue,
    suffix: bool,
    comparison: ByteComparison,
    meter: &mut EvaluationMeter,
) -> ExpressionResult<ExpressionValue> {
    let (text, affix) = (bytes(text)?, bytes(affix)?);
    let mut offset = 0;
    loop {
        meter.work(1)?;
        if affix.len() > text.len() {
            return Ok(ExpressionValue::bool(false));
        }
        let base = if suffix { text.len() - affix.len() } else { 0 };
        let end = (offset + WORD).min(affix.len());
        let (Some(window), Some(chunk)) =
            (text.get(base + offset..base + end), affix.get(offset..end))
        else {
            return Err(Error::invariant("affix windows stay inside the text"));
        };
        if !comparison.chunks_match(window, chunk) {
            return Ok(ExpressionValue::bool(false));
        }
        offset = end;
        if end == affix.len() {
            return Ok(ExpressionValue::bool(true));
        }
    }
}
