use std::cmp::Ordering;

/// Byte normalization policy for metered UTF-8 ordering and prefix matching.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextPrefixDomain {
    /// Exact UTF-8 byte ordering without case folding or allocation.
    ExactUtf8,
    /// ASCII-lowercased UTF-8 byte ordering (preserves UTF-8 character boundaries, zero allocation).
    AsciiCaseInsensitive,
}

impl TextPrefixDomain {
    #[inline]
    const fn normalize(self, byte: u8) -> u8 {
        match self {
            Self::ExactUtf8 => byte,
            Self::AsciiCaseInsensitive => byte.to_ascii_lowercase(),
        }
    }
}

/// Ordering of a candidate text key relative to a prefix probe.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PrefixOrder {
    Before,
    Matches,
    After,
}

/// Metered byte-by-byte UTF-8 comparison charging 1 work unit per compared byte.
/// Complexity: O(min(|left|, |right|)) time, O(1) space.
pub fn compare_text_metered<E>(
    left: &str,
    right: &str,
    order: TextPrefixDomain,
    mut checkpoint: impl FnMut(u64) -> Result<(), E>,
) -> Result<Ordering, E> {
    for (a, b) in left.bytes().zip(right.bytes()) {
        checkpoint(1)?;
        let cmp = order.normalize(a).cmp(&order.normalize(b));
        if cmp != Ordering::Equal {
            return Ok(cmp);
        }
    }
    checkpoint(1)?;
    Ok(left.len().cmp(&right.len()))
}

/// Metered prefix ordering (`Before` / `Matches` / `After`) charging 1 work unit per probe byte.
/// Complexity: O(|prefix|) time, O(1) space.
pub fn prefix_order_metered<E>(
    key: &str,
    prefix: &str,
    order: TextPrefixDomain,
    mut checkpoint: impl FnMut(u64) -> Result<(), E>,
) -> Result<PrefixOrder, E> {
    checkpoint(1)?;
    let key_bytes = key.as_bytes();
    for (index, prefix_byte) in prefix.bytes().enumerate() {
        checkpoint(1)?;
        let Some(&key_byte) = key_bytes.get(index) else {
            return Ok(PrefixOrder::Before);
        };
        match order.normalize(key_byte).cmp(&order.normalize(prefix_byte)) {
            Ordering::Less => return Ok(PrefixOrder::Before),
            Ordering::Greater => return Ok(PrefixOrder::After),
            Ordering::Equal => {}
        }
    }
    Ok(PrefixOrder::Matches)
}

/// Sound prefix pruning check over `[lower, upper]` text bounds.
/// Complexity: O(|prefix|) time, O(1) space.
pub fn prefix_bounds_may_match_metered<E>(
    lower: &str,
    upper: &str,
    prefix: &str,
    order: TextPrefixDomain,
    mut checkpoint: impl FnMut(u64) -> Result<(), E>,
) -> Result<bool, E> {
    Ok(
        prefix_order_metered(lower, prefix, order, &mut checkpoint)? != PrefixOrder::After
            && prefix_order_metered(upper, prefix, order, &mut checkpoint)? != PrefixOrder::Before,
    )
}

/// Sound inverse-watch pruning check asking whether any UTF-8 prefix of `row` lies in `[lower, upper]`.
/// Complexity: O(|lower| + |upper|) time, O(1) space.
pub fn prefix_watch_bounds_may_match_metered<E>(
    lower: &str,
    upper: &str,
    row: &str,
    order: TextPrefixDomain,
    mut checkpoint: impl FnMut(u64) -> Result<(), E>,
) -> Result<bool, E> {
    checkpoint(1)?;
    let row_bytes = row.as_bytes();
    for (index, lower_byte) in lower.bytes().enumerate() {
        checkpoint(1)?;
        let Some(&row_byte) = row_bytes.get(index) else {
            return Ok(false);
        };
        match order.normalize(row_byte).cmp(&order.normalize(lower_byte)) {
            Ordering::Less => return Ok(false),
            Ordering::Greater => {
                let mut end = index + 1;
                while !row.is_char_boundary(end) {
                    checkpoint(1)?;
                    end += 1;
                }
                return Ok(
                    compare_text_metered(&row[..end], upper, order, &mut checkpoint)?
                        != Ordering::Greater,
                );
            }
            Ordering::Equal => {}
        }
    }
    Ok(true)
}

impl TextPrefixDomain {
    /// Compare sparse keys. Present values use the same normalized order as
    /// prefix matching. Missing values sort before every present value.
    pub fn compare_keys<E>(
        self,
        left: Option<&str>,
        right: Option<&str>,
        mut checkpoint: impl FnMut(u64) -> Result<(), E>,
    ) -> Result<Ordering, E> {
        match (left, right) {
            (Some(left), Some(right)) => compare_text_metered(left, right, self, checkpoint),
            (left, right) => {
                checkpoint(1)?;
                Ok(left.is_some().cmp(&right.is_some()))
            }
        }
    }

    /// Check a borrowed optional source key. Missing keys match no prefix.
    pub fn matches<E>(
        self,
        key: Option<&str>,
        prefix: &str,
        mut checkpoint: impl FnMut(u64) -> Result<(), E>,
    ) -> Result<bool, E> {
        if let Some(key) = key {
            Ok(prefix_order_metered(key, prefix, self, checkpoint)? == PrefixOrder::Matches)
        } else {
            checkpoint(1)?;
            Ok(false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optional_text_and_ascii_folding_preserve_byte_order_and_watch_pruning() {
        use TextPrefixDomain::*;
        let pay = |_| Ok::<_, ()>(());
        assert!(AsciiCaseInsensitive
            .matches(Some("TéX"), "téx", pay)
            .unwrap());
        assert!(!AsciiCaseInsensitive
            .matches(Some("TÉX"), "téx", pay)
            .unwrap());
        assert!(!ExactUtf8.matches(Some("test"), "T", pay).unwrap());
        assert!(!ExactUtf8.matches(None, "", pay).unwrap());
        assert_eq!(
            ExactUtf8.compare_keys(None, Some(""), pay),
            Ok(Ordering::Less)
        );
        assert!(
            prefix_bounds_may_match_metered("aa", "bB", "B", AsciiCaseInsensitive, pay).unwrap()
        );
        assert!(
            !prefix_bounds_may_match_metered("aa", "bB", "C", AsciiCaseInsensitive, pay).unwrap()
        );
        assert!(prefix_watch_bounds_may_match_metered("è", "é", "éclair", ExactUtf8, pay).unwrap());
        assert!(
            !prefix_watch_bounds_may_match_metered("è", "é", "êclair", ExactUtf8, pay).unwrap()
        );
    }
}

/// Stable slot and optional borrowed UTF-8 key. The slot breaks normalized-key
/// ties. Borrowed keys remain valid for the native image's lifetime.
#[derive(Clone, Copy, Debug)]
pub struct TextPrefixKey<'a> {
    pub slot: u64,
    pub text: Option<&'a str>,
}

impl Ord for TextPrefixKey<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.slot.cmp(&other.slot)
    }
}

impl PartialOrd for TextPrefixKey<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Eq for TextPrefixKey<'_> {}
impl PartialEq for TextPrefixKey<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.slot == other.slot
    }
}

impl<'key> crate::RelationalAugmentedIndexDomain<TextPrefixKey<'key>> for TextPrefixDomain {
    type Summary = Option<[&'key str; 2]>;

    fn compare(
        &self,
        left: TextPrefixKey<'key>,
        right: TextPrefixKey<'key>,
        work: &worth_execution::ExecutionWorkLoan,
    ) -> Result<Ordering, worth_execution::ExecutionWorkLoanDenial> {
        self.compare_keys(left.text, right.text, |units| work.checkpoint(units))
    }

    fn source_summary(&self, key: TextPrefixKey<'key>) -> Self::Summary {
        key.text.map(|text| [text; 2])
    }

    fn combine(&self, left: &Self::Summary, right: &Self::Summary) -> Self::Summary {
        match (left, right) {
            (Some([lower, _]), Some([_, upper])) => Some([lower, upper]),
            (present, None) | (None, present) => *present,
        }
    }
}
