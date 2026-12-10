//! String and Bytes builtins as resumable jobs: scalar counts, scalar
//! slices, containment, and affixes, exact or ASCII case-insensitive, each
//! charge one work unit per 8-byte word they inspect, and a copied slice pays
//! for its words before the copy.

use std::task::Poll;

use super::text::{ByteComparison, Matcher, ScalarCount, ScalarRange, WORD};
use crate::error::{Error, ExpressionResult};
use crate::width::usize_to_u64;

use super::cost::words;
use super::invariant::Established;
use super::jobs::{ready, Job};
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

#[derive(Debug)]
pub(super) enum TextJob {
    /// `length(string)`.
    Count {
        text: ExpressionValue,
        count: ScalarCount,
    },
    /// `slice(string, low, high)` while its byte range is found.
    Range {
        text: ExpressionValue,
        range: ScalarRange,
    },
    /// A found slice, paying for its words before it is copied.
    Copy {
        source: ExpressionValue,
        start: usize,
        end: usize,
        owed: u64,
    },
    Contains {
        haystack: ExpressionValue,
        needle: ExpressionValue,
        matcher: Matcher,
    },
    /// A prefix or suffix test, one word of the affix per step.
    Affix {
        text: ExpressionValue,
        affix: ExpressionValue,
        suffix: bool,
        comparison: ByteComparison,
        offset: usize,
    },
}

impl TextJob {
    pub(super) fn count(text: ExpressionValue) -> Job {
        Job::Text(Box::new(Self::Count {
            text,
            count: ScalarCount::default(),
        }))
    }

    /// `None` when the bounds can never select a slice.
    pub(super) fn range(text: ExpressionValue, low: i128, high: i128) -> Option<Job> {
        let range = ScalarRange::new(low, high)?;
        Some(Job::Text(Box::new(Self::Range { text, range })))
    }

    /// Bytes `[start, end)` of `source`, which the caller has bounds-checked.
    pub(super) fn copy(source: ExpressionValue, start: usize, end: usize) -> Job {
        Job::Text(Box::new(Self::Copy {
            owed: words(usize_to_u64(end - start)),
            source,
            start,
            end,
        }))
    }

    /// Allocates the needle's failure table before the scan starts.
    pub(super) fn contains(
        haystack: ExpressionValue,
        needle: ExpressionValue,
        comparison: ByteComparison,
        meter: &mut EvaluationMeter,
    ) -> ExpressionResult<Job> {
        meter.allocate(Matcher::table_bytes(bytes(&needle)?))?;
        let matcher = Matcher::new(bytes(&needle)?, comparison);
        Ok(Job::Text(Box::new(Self::Contains {
            haystack,
            needle,
            matcher,
        })))
    }

    pub(super) fn affix(
        text: ExpressionValue,
        affix: ExpressionValue,
        suffix: bool,
        comparison: ByteComparison,
    ) -> Job {
        Job::Text(Box::new(Self::Affix {
            text,
            affix,
            suffix,
            comparison,
            offset: 0,
        }))
    }

    pub(super) fn step(
        &mut self,
        meter: &mut EvaluationMeter,
    ) -> ExpressionResult<Poll<ExpressionValue>> {
        loop {
            let found = match self {
                Self::Copy {
                    source,
                    start,
                    end,
                    owed,
                } => {
                    ready!(meter.prepay(owed));
                    let length = usize_to_u64(*end - *start);
                    meter.allocate(length + 16)?;
                    meter.copied(length);
                    const FOUND: &str = "a found slice lies on scalar boundaries of its source";
                    let slice = if let Repr::String(text) = &source.0 {
                        ExpressionValue::string(text.get(*start..*end).established(FOUND)?)
                    } else {
                        ExpressionValue::bytes(bytes(source)?.get(*start..*end).established(FOUND)?)
                    };
                    meter.allocate(16)?;
                    return Ok(Poll::Ready(ExpressionValue::some(slice)));
                }
                _ if meter.work(1)?.is_pending() => return Ok(Poll::Pending),
                Self::Count { text, count } => match count.step(bytes(text)?) {
                    Some(scalars) => return Ok(Poll::Ready(ExpressionValue::integer(scalars))),
                    None => continue,
                },
                Self::Range { text, range } => match range.step(bytes(text)?) {
                    None => continue,
                    Some(None) => return Ok(Poll::Ready(ExpressionValue::none())),
                    Some(Some(found)) => (text.clone(), found),
                },
                Self::Contains {
                    haystack,
                    needle,
                    matcher,
                } => match matcher.step(bytes(haystack)?, bytes(needle)?)? {
                    Some(contained) => return Ok(Poll::Ready(ExpressionValue::bool(contained))),
                    None => continue,
                },
                Self::Affix {
                    text,
                    affix,
                    suffix,
                    comparison,
                    offset,
                } => {
                    let (text, affix) = (bytes(text)?, bytes(affix)?);
                    if affix.len() > text.len() {
                        return Ok(Poll::Ready(ExpressionValue::bool(false)));
                    }
                    let base = if *suffix { text.len() - affix.len() } else { 0 };
                    let end = (*offset + WORD).min(affix.len());
                    let (Some(window), Some(chunk)) = (
                        text.get(base + *offset..base + end),
                        affix.get(*offset..end),
                    ) else {
                        return Err(Error::invariant("affix windows stay inside the text"));
                    };
                    if !comparison.chunks_match(window, chunk) {
                        return Ok(Poll::Ready(ExpressionValue::bool(false)));
                    }
                    *offset = end;
                    if end == affix.len() {
                        return Ok(Poll::Ready(ExpressionValue::bool(true)));
                    }
                    continue;
                }
            };
            let (source, (start, end)) = found;
            *self = Self::Copy {
                owed: words(usize_to_u64(end - start)),
                source,
                start,
                end,
            };
        }
    }
}
