//! Table-side reference for disclosed BM25 ranking.
use super::{Bm25CorpusStats, ScoredRow};
use std::collections::BTreeSet;

pub(super) fn brute_force(
    rows: &[(u64, u64, Vec<(u32, u64)>)],
    keys: &[u32],
    k: usize,
) -> (Bm25CorpusStats, Vec<ScoredRow<u64>>) {
    let total_docs = rows.len() as u64;
    let length_sum = rows
        .iter()
        .map(|(_, len, _)| u128::from(*len))
        .sum::<u128>();
    let avg_doc_len = length_sum.checked_div(u128::from(total_docs)).unwrap_or(0) as u64;
    let stats = Bm25CorpusStats {
        total_docs,
        avg_doc_len,
    };
    let terms: Vec<_> = keys
        .iter()
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(|key| {
            let df = rows
                .iter()
                .filter(|(_, _, postings)| frequency(postings, key) != 0)
                .count();
            let idf = if df == 0 {
                0
            } else {
                100 * (2 * u128::from(total_docs) + 1) / (2 * df as u128 + 1)
            };
            (key, idf)
        })
        .collect();
    let avg = u128::from(avg_doc_len.max(1));
    let mut result = Vec::new();
    for (row_id, len, postings) in rows {
        let mut score = 0u64;
        for &(key, idf) in &terms {
            let tf = u128::from(frequency(postings, key));
            let norm = (8800 * avg * tf) / (40 * avg * tf + 12 * avg + 36 * u128::from(*len));
            score += (idf * norm / 100) as u64;
        }
        if score != 0 {
            result.push(ScoredRow {
                row_id: *row_id,
                score,
            });
        }
    }
    result.sort_unstable_by_key(|row| (std::cmp::Reverse(row.score), row.row_id));
    result.truncate(k);
    (stats, result)
}

fn frequency(postings: &[(u32, u64)], key: u32) -> u64 {
    postings
        .iter()
        .filter(|(term, _)| *term == key)
        .fold(0u64, |tf, (_, magnitude)| tf.saturating_add(*magnitude))
}
