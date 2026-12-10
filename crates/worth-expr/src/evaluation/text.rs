//! Resumable String and Bytes scans.
//!
//! String order and equality are ordinal over Unicode scalars, which is
//! bytewise order over UTF-8, so containment and affixes compare bytes. Each
//! scanner advances one 8-byte word per call, so the evaluator charges one
//! work unit per word and can suspend between any two words. Early exits
//! stop at a word boundary of the scan stream, so the cost never depends on
//! where a slice ended. ASCII case-insensitive matching folds bytes as it
//! compares them, so it scans the same words at the same cost.

use crate::error::ExpressionResult;
use crate::width::usize_to_u64;

use super::invariant::Established;

/// Bytes a scanner consumes per step.
pub(crate) const WORD: usize = 8;

/// How containment and affix scans compare bytes.
///
/// ASCII folding changes only `A..=Z`, which never occur inside a multi-byte
/// UTF-8 scalar, so a folded match still starts and ends on scalar
/// boundaries and non-ASCII text compares exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ByteComparison {
    Exact,
    IgnoreAsciiCase,
}

impl ByteComparison {
    fn fold(self, byte: u8) -> u8 {
        match self {
            Self::Exact => byte,
            Self::IgnoreAsciiCase => byte.to_ascii_lowercase(),
        }
    }

    /// Whether two equally long chunks match under this comparison.
    pub(crate) fn chunks_match(self, a: &[u8], b: &[u8]) -> bool {
        match self {
            Self::Exact => a == b,
            Self::IgnoreAsciiCase => a.eq_ignore_ascii_case(b),
        }
    }
}

/// Whether `byte` starts a UTF-8 scalar rather than continuing one.
fn starts_scalar(byte: u8) -> bool {
    // Continuation bytes are exactly `0b10xx_xxxx`.
    byte & 0xc0 != 0x80
}

/// Counts the Unicode scalars of a String.
#[derive(Debug, Clone, Default)]
pub(crate) struct ScalarCount {
    offset: usize,
    scalars: i128,
}

impl ScalarCount {
    /// Scans the next word; the count once `text` is exhausted.
    pub(crate) fn step(&mut self, text: &[u8]) -> Option<i128> {
        let end = (self.offset + WORD).min(text.len());
        // `offset` is the previous `end`, never past the text.
        let chunk = text.get(self.offset..end).unwrap_or_default();
        let starts: i128 = chunk
            .iter()
            .map(|byte| i128::from(starts_scalar(*byte)))
            .sum();
        self.scalars += starts;
        self.offset = end;
        (end == text.len()).then_some(self.scalars)
    }
}

/// Finds the byte range of scalars `[low, high)`.
#[derive(Debug, Clone)]
pub(crate) struct ScalarRange {
    low: i128,
    high: i128,
    offset: usize,
    scalars: i128,
    start: Option<usize>,
}

impl ScalarRange {
    /// `None` for bounds that can never be valid.
    pub(crate) fn new(low: i128, high: i128) -> Option<Self> {
        (0 <= low && low <= high).then_some(Self {
            low,
            high,
            offset: 0,
            scalars: 0,
            start: None,
        })
    }

    /// Scans the next word. `Some(None)` reports bounds past the end.
    pub(crate) fn step(&mut self, text: &[u8]) -> Option<Option<(usize, usize)>> {
        let end = (self.offset + WORD).min(text.len());
        for index in self.offset..=end {
            // The word's end is its successor's first byte, except at the
            // end of the text, which always bounds a scalar.
            let boundary = index == text.len()
                || (index < end && text.get(index).is_some_and(|byte| starts_scalar(*byte)));
            if !boundary {
                continue;
            }
            if self.scalars == self.low {
                self.start = Some(index);
            }
            if self.scalars == self.high {
                return Some(self.start.map(|start| (start, index)));
            }
            self.scalars += 1;
        }
        self.offset = end;
        (end == text.len()).then_some(None)
    }
}

/// Knuth-Morris-Pratt containment: the needle's failure table, then the
/// haystack, one word of the combined stream per step. Folding both sides
/// per byte is KMP over the folded strings, so the table stays valid.
#[derive(Debug, Clone)]
pub(crate) struct Matcher {
    comparison: ByteComparison,
    table: Vec<usize>,
    /// Needle bytes processed into the table.
    built: usize,
    /// Haystack bytes scanned.
    offset: usize,
    matched: usize,
}

impl Matcher {
    /// Scratch the failure table needs, in bytes.
    pub(crate) fn table_bytes(needle: &[u8]) -> u64 {
        usize_to_u64(needle.len()) * 8
    }

    pub(crate) fn new(needle: &[u8], comparison: ByteComparison) -> Self {
        Self {
            comparison,
            table: vec![0; needle.len()],
            built: 1.min(needle.len()),
            offset: 0,
            matched: 0,
        }
    }

    /// Advances one word; the answer once it is known.
    pub(crate) fn step(
        &mut self,
        haystack: &[u8],
        needle: &[u8],
    ) -> ExpressionResult<Option<bool>> {
        if needle.is_empty() {
            return Ok(Some(true));
        }
        let comparison = self.comparison;
        let byte_at = |bytes: &[u8], index: usize| {
            let byte = bytes.get(index).map(|byte| comparison.fold(*byte));
            byte.established("matcher positions stay inside their text")
        };
        let mut budget = WORD;
        while budget > 0 && self.built < needle.len() {
            let byte = byte_at(needle, self.built)?;
            let mut matched = self.failure(self.built)?;
            while matched > 0 && byte != byte_at(needle, matched)? {
                matched = self.failure(matched)?;
            }
            if byte == byte_at(needle, matched)? {
                matched += 1;
            }
            let entry = self.table.get_mut(self.built);
            *entry.established("the failure table spans the needle")? = matched;
            self.built += 1;
            budget -= 1;
        }
        while budget > 0 && self.offset < haystack.len() {
            let byte = byte_at(haystack, self.offset)?;
            while self.matched > 0 && byte != byte_at(needle, self.matched)? {
                self.matched = self.failure(self.matched)?;
            }
            if byte == byte_at(needle, self.matched)? {
                self.matched += 1;
            }
            self.offset += 1;
            budget -= 1;
            if self.matched == needle.len() {
                return Ok(Some(true));
            }
        }
        let exhausted = self.built == needle.len() && self.offset == haystack.len();
        Ok(exhausted.then_some(false))
    }

    /// The longest proper border of the needle's first `length` bytes.
    fn failure(&self, length: usize) -> ExpressionResult<usize> {
        let entry = length
            .checked_sub(1)
            .and_then(|index| self.table.get(index));
        entry
            .copied()
            .established("borders are taken of built, nonempty prefixes")
    }
}
