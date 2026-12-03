//! Framework-side canonicalization of multi-key `(Key, Tf)` postings emitted
//! for one Source row (`proofs/lean/managed_multikey_index/ManagedMultikeyIndex/CanonicalEmit.lean`).
//!
//! Guarantees strictly ascending unique keys, duplicate keys combined by
//! saturating term-frequency summation for BM25, and zero-`tf` entries dropped.

/// Canonicalize raw `(key, tf)` emissions for one row:
/// 1. Drops zero-`tf` entries.
/// 2. Sorts strictly ascending by `key`.
/// 3. Combines duplicate keys by summing `tf` (saturating on `u64::MAX`).
pub fn canonicalize_emit<K: Ord>(raw: impl IntoIterator<Item = (K, u64)>) -> Vec<(K, u64)> {
    let mut entries: Vec<(K, u64)> = raw.into_iter().filter(|(_, tf)| *tf > 0).collect();
    if entries.len() <= 1 {
        return entries;
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out: Vec<(K, u64)> = Vec::with_capacity(entries.len());
    for (key, tf) in entries {
        if let Some(last) = out.last_mut()
            && last.0 == key
        {
            last.1 = last.1.saturating_add(tf);
            continue;
        }
        out.push((key, tf));
    }
    out
}
