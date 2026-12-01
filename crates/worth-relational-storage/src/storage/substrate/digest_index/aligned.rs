//! Aligned key-range subtrees of the canonical Patricia commitment.
//!
//! A [`DigestIndex`]'s shape depends only on its keys, so the keys of one
//! aligned range `[first, first + 2^span)` form exactly one subtree whenever
//! any is present. A region head page's content summary carries that
//! subtree's root; composing every page's root rebuilds the whole index digest
//! bit-for-bit without reading a page.
use super::{direction, empty_digest, hash, DigestIndex, DigestIndexError};
use serde::{Deserialize, Serialize};

/// The root of the subtree holding every key of one aligned range: its
/// smallest key, its critical bit (`128` for a single leaf) and its digest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AlignedSubtree {
    pub key: u64,
    pub bit: u32,
    pub digest: [u8; 32],
}

impl AlignedSubtree {
    /// The one-key subtree of `key` holding `value`: composing leaves of
    /// ascending keys rebuilds an index without a reconstruction lane.
    pub fn leaf(key: u64, value: [u8; 32]) -> Self {
        Self {
            key,
            bit: 128,
            digest: hash(1, &[&(key as u128).to_be_bytes(), &value]),
        }
    }

    /// Whether this root can be the subtree of the range starting at `first`
    /// spanning `2^span_bits` keys.
    pub fn fits(&self, first: u64, span_bits: u32) -> bool {
        let prefix_bits = 128 - span_bits;
        self.bit >= prefix_bits
            && self.bit <= 128
            && ((self.key as u128) ^ (first as u128)).leading_zeros() >= prefix_bits
    }
}

impl DigestIndex {
    /// The subtree holding every key of `[first, first + 2^span_bits)`, or
    /// `None` when the range holds no key. `first` must be range aligned.
    pub fn aligned_subtree(
        &self,
        first: u64,
        span_bits: u32,
    ) -> Result<Option<AlignedSubtree>, DigestIndexError> {
        let prefix_bits = 128 - span_bits;
        let first = first as u128;
        let mut node = self.root.as_deref();
        while let Some(current) = node {
            if (current.key ^ first).leading_zeros() < current.bit.min(prefix_bits) {
                return Ok(None);
            }
            if current.bit >= prefix_bits {
                return Ok(Some(AlignedSubtree {
                    key: u64::try_from(current.key).map_err(|_| DigestIndexError::NonCanonicalKeys)?,
                    bit: current.bit,
                    digest: current.digest(),
                }));
            }
            let children = current
                .children
                .as_ref()
                .ok_or(DigestIndexError::OpaqueBranch)?;
            node = Some(&children[direction(first, current.bit)]);
        }
        Ok(None)
    }

    /// The digest of the index whose keys are exactly the union of `subtrees`:
    /// strictly ascending roots of distinct aligned ranges of one span.
    pub fn compose_aligned(subtrees: &[AlignedSubtree]) -> [u8; 32] {
        fn node(subtrees: &[AlignedSubtree]) -> [u8; 32] {
            let [first, .., last] = subtrees else {
                return subtrees[0].digest;
            };
            let bit = ((first.key as u128) ^ (last.key as u128)).leading_zeros();
            let split = subtrees
                .iter()
                .position(|subtree| direction(subtree.key as u128, bit) == 1)
                .expect(/* Proof: first and last differ at `bit`, so last sits on the right; ascending order puts every right key after every left key. */ "a crit bit splits ascending keys");
            hash(
                2,
                &[
                    &bit.to_be_bytes(),
                    &node(&subtrees[..split]),
                    &node(&subtrees[split..]),
                ],
            )
        }
        if subtrees.is_empty() {
            empty_digest()
        } else {
            node(subtrees)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(key: u64) -> [u8; 32] {
        let mut digest = [0; 32];
        digest[..8].copy_from_slice(&key.to_be_bytes());
        digest
    }

    #[test]
    fn page_subtrees_and_leaves_compose_to_the_whole_index_digest() {
        for keys in [
            vec![0_u64, 1, 31, 32, 95, 200, 767],
            vec![5],
            vec![64, 65],
            vec![0, 32, 64, 96, 128],
        ] {
            let mut whole = DigestIndex::default();
            for key in &keys {
                whole.set(*key as u128, Some(value(*key))).unwrap();
            }
            let pages: Vec<_> = (0..1024_u64)
                .step_by(32)
                .filter_map(|first| whole.aligned_subtree(first, 5).unwrap())
                .collect();
            assert!(pages
                .iter()
                .all(|page| page.fits(page.key - page.key % 32, 5)));
            assert_eq!(DigestIndex::compose_aligned(&pages), whole.digest());
            let leaves: Vec<_> = keys.iter().map(|key| AlignedSubtree::leaf(*key, value(*key))).collect();
            assert_eq!(DigestIndex::compose_aligned(&leaves), whole.digest());
        }
        assert_eq!(
            DigestIndex::compose_aligned(&[]),
            DigestIndex::default().digest()
        );
    }
}
