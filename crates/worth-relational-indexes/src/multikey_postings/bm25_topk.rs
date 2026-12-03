//! Quantized integer BM25 scoring, bounded `Copy + Eq` block summaries, and
//! sound branch-and-bound top-k ranked reads
//! (`proofs/lean/managed_multikey_index/ManagedMultikeyIndex/{BM25,TopK,TopKBM25}.lean`).
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

use super::posting_index::{MultikeyPostingIndex, PostingBlock};

/// Bounded inline per-term summary for one posting block (`Copy + Eq`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct Bm25BlockSummary {
    pub max_tf: u64,
    pub min_doc_len: u64,
    pub doc_count: u64,
}

/// Corpus-wide BM25 statistics folded from the pinned root's authorized rows.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct Bm25CorpusStats {
    pub total_docs: u64,
    pub avg_doc_len: u64,
}

/// One scored top-k hit. Ordering puts higher `score` first, breaking ties by
/// smaller `row_id` ascending (deterministic).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ScoredRow<R> {
    pub row_id: R,
    pub score: u64,
}

/// Outcome of a branch-and-bound top-k BM25 read, with pruning observability.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TopKResult<R> {
    pub hits: Vec<ScoredRow<R>>,
    pub stats: Bm25CorpusStats,
    pub blocks_visited: usize,
    pub blocks_pruned: usize,
}

/// Quantized integer IDF (`BM25.lean: idfQuant`).
pub const fn idf_quant(total_docs: u64, df: u64) -> u64 {
    if df == 0 || total_docs == 0 {
        return 0;
    }
    let num = (total_docs as u128).saturating_mul(2).saturating_add(1).saturating_mul(100);
    let den = (df as u128).saturating_mul(2).saturating_add(1);
    (num / den) as u64
}

/// Quantized integer BM25 TF saturation (`k1 = 1.2`, `b = 0.75`, `BM25.lean: tfNormQuant`).
pub const fn tf_norm_quant(tf: u64, doc_len: u64, avg_doc_len: u64) -> u64 {
    let avg = if avg_doc_len == 0 { 1u128 } else { avg_doc_len as u128 };
    let tf_u = tf as u128;
    let dl_u = doc_len as u128;
    let num = 8800u128.saturating_mul(avg).saturating_mul(tf_u);
    let den = 40u128
        .saturating_mul(avg)
        .saturating_mul(tf_u)
        .saturating_add(12u128.saturating_mul(avg))
        .saturating_add(36u128.saturating_mul(dl_u));
    if den == 0 {
        0
    } else {
        (num / den) as u64
    }
}

/// Quantized integer BM25 contribution of one term (`BM25.lean: bm25TermScore`).
pub const fn bm25_term_score(tf: u64, doc_len: u64, stats: Bm25CorpusStats, term_df: u64) -> u64 {
    let idf = idf_quant(stats.total_docs, term_df) as u128;
    let norm = tf_norm_quant(tf, doc_len, stats.avg_doc_len) as u128;
    (idf.saturating_mul(norm) / 100) as u64
}

/// Sound upper bound on any row's single-term BM25 score inside a block
/// (`BM25.lean: blockBm25UpperBound_sound`).
pub const fn block_bm25_upper_bound(
    summary: Bm25BlockSummary,
    stats: Bm25CorpusStats,
    term_df: u64,
) -> u64 {
    if summary.doc_count == 0 {
        return 0;
    }
    bm25_term_score(summary.max_tf, summary.min_doc_len, stats, term_df)
}

/// Multi-term quantized BM25 score of a single document (`BM25.lean: bm25RowScore`).
pub fn bm25_row_score<K: Ord>(
    doc_len: u64,
    term_tfs: &[(K, u64)],
    query_keys: &[K],
    stats: Bm25CorpusStats,
    df_of: &BTreeMap<K, u64>,
) -> u64 {
    let mut sum = 0u64;
    for key in query_keys {
        let tf = term_tfs
            .iter()
            .find(|(k, _)| k == key)
            .map_or(0, |(_, tf)| *tf);
        let df = df_of.get(key).copied().unwrap_or(0);
        sum = sum.saturating_add(bm25_term_score(tf, doc_len, stats, df));
    }
    sum
}

/// Branch-and-bound top-k quantized BM25 search over `index`.
///
/// - Deduplicates `query_keys` before scoring.
/// - Folds `Bm25CorpusStats` and per-term `df` over **authorized** rows only
///   (`authorize(row_id) == true`), preventing unauthorized rows from leaking
///   into IDF, `avg_doc_len`, or top-k rankings.
/// - Visits posting blocks in descending sound upper-bound order and prunes
///   any block whose sound upper bound cannot beat the current k-th threshold.
pub fn top_k_bm25<K: Ord + Clone, R: Copy + Ord>(
    index: &MultikeyPostingIndex<K, R>,
    query_keys: &[K],
    k: usize,
    authorize: impl Fn(R) -> bool,
) -> TopKResult<R> {
    let unique_keys: Vec<K> = query_keys.iter().cloned().collect::<BTreeSet<_>>().into_iter().collect();
    let (stats, df_map) = fold_authorized_stats(index, &unique_keys, &authorize);
    if k == 0 || unique_keys.is_empty() || stats.total_docs == 0 {
        return TopKResult {
            hits: Vec::new(),
            stats,
            blocks_visited: 0,
            blocks_pruned: 0,
        };
    }

    // Build max-heap of (sound_multi_term_ub, key_idx, block_idx).
    // For each block [min_row..=max_row] of term `key_idx`, another query term
    // can only contribute if it has a posting block overlapping [min_row..=max_row].
    let mut work_heap: BinaryHeap<(u64, Reverse<usize>, Reverse<usize>)> = BinaryHeap::new();
    for (key_idx, key) in unique_keys.iter().enumerate() {
        let df = df_map.get(key).copied().unwrap_or(0);
        if df == 0 {
            continue;
        }
        for (block_idx, block) in index.blocks_for_key(key).iter().enumerate() {
            let Some((min_row, max_row)) = block_row_bounds(block) else {
                continue;
            };
            let self_ub = block_bm25_upper_bound(block.summary, stats, df);
            let mut combined_ub = self_ub;
            for (other_idx, other_key) in unique_keys.iter().enumerate() {
                if other_idx == key_idx {
                    continue;
                }
                let other_df = df_map.get(other_key).copied().unwrap_or(0);
                if other_df == 0 {
                    continue;
                }
                let overlap_ub = index
                    .blocks_for_key(other_key)
                    .iter()
                    .filter(|ob| {
                        block_row_bounds(ob)
                            .is_some_and(|(o_min, o_max)| o_min <= max_row && min_row <= o_max)
                    })
                    .map(|ob| block_bm25_upper_bound(ob.summary, stats, other_df))
                    .max()
                    .unwrap_or(0);
                combined_ub = combined_ub.saturating_add(overlap_ub);
            }
            work_heap.push((combined_ub, Reverse(key_idx), Reverse(block_idx)));
        }
    }

    // Track exact scores of evaluated authorized candidates so multi-term rows are scored once.
    let mut scored_rows: BTreeSet<R> = BTreeSet::new();
    let mut top_hits: Vec<ScoredRow<R>> = Vec::with_capacity(k + 1);
    let mut blocks_visited = 0usize;
    let mut blocks_pruned = 0usize;

    while let Some((block_ub, Reverse(key_idx), Reverse(block_idx))) = work_heap.pop() {
        if top_hits.len() == k && block_ub < top_hits[k - 1].score {
            blocks_pruned += 1 + work_heap.len();
            break;
        }
        blocks_visited += 1;
        let block = &index.blocks_for_key(&unique_keys[key_idx])[block_idx];
        for entry in &block.entries {
            if !scored_rows.insert(entry.row_id) || !authorize(entry.row_id) {
                continue;
            }
            let score = score_row_across_terms(index, entry.row_id, entry.doc_len, &unique_keys, stats, &df_map);
            if score == 0 {
                continue;
            }
            insert_top_k(&mut top_hits, ScoredRow { row_id: entry.row_id, score }, k);
        }
    }

    TopKResult {
        hits: top_hits,
        stats,
        blocks_visited,
        blocks_pruned,
    }
}

fn block_row_bounds<R: Copy>(block: &PostingBlock<R>) -> Option<(R, R)> {
    Some((block.entries.first()?.row_id, block.entries.last()?.row_id))
}

fn fold_authorized_stats<K: Ord + Clone, R: Copy + Ord>(
    index: &MultikeyPostingIndex<K, R>,
    unique_keys: &[K],
    authorize: &impl Fn(R) -> bool,
) -> (Bm25CorpusStats, BTreeMap<K, u64>) {
    let mut total_docs = 0u64;
    let mut total_len = 0u128;
    for (&row_id, meta) in index.docs() {
        if authorize(row_id) {
            total_docs += 1;
            total_len = total_len.saturating_add(u128::from(meta.doc_len));
        }
    }
    let avg_doc_len = if total_docs == 0 {
        0
    } else {
        (total_len / u128::from(total_docs)) as u64
    };
    let mut df_map = BTreeMap::new();
    for key in unique_keys {
        let mut df = 0u64;
        for block in index.blocks_for_key(key) {
            for entry in &block.entries {
                if authorize(entry.row_id) {
                    df += 1;
                }
            }
        }
        df_map.insert(key.clone(), df);
    }
    (
        Bm25CorpusStats {
            total_docs,
            avg_doc_len,
        },
        df_map,
    )
}

fn score_row_across_terms<K: Ord, R: Copy + Ord>(
    index: &MultikeyPostingIndex<K, R>,
    row_id: R,
    doc_len: u64,
    unique_keys: &[K],
    stats: Bm25CorpusStats,
    df_map: &BTreeMap<K, u64>,
) -> u64 {
    let mut total = 0u64;
    for key in unique_keys {
        let df = df_map.get(key).copied().unwrap_or(0);
        if df == 0 {
            continue;
        }
        if let Some(tf) = lookup_row_tf(index, key, row_id) {
            total = total.saturating_add(bm25_term_score(tf, doc_len, stats, df));
        }
    }
    total
}

fn lookup_row_tf<K: Ord, R: Copy + Ord>(
    index: &MultikeyPostingIndex<K, R>,
    key: &K,
    row_id: R,
) -> Option<u64> {
    let blocks = index.blocks_for_key(key);
    let idx = blocks
        .iter()
        .position(|b| b.entries.last().is_some_and(|last| row_id <= last.row_id))?;
    let pos = blocks[idx]
        .entries
        .binary_search_by_key(&row_id, |e| e.row_id)
        .ok()?;
    Some(blocks[idx].entries[pos].tf)
}

fn insert_top_k<R: Copy + Ord>(hits: &mut Vec<ScoredRow<R>>, candidate: ScoredRow<R>, k: usize) {
    let pos = hits
        .binary_search_by(|existing| {
            candidate
                .score
                .cmp(&existing.score)
                .then_with(|| existing.row_id.cmp(&candidate.row_id))
        })
        .unwrap_or_else(|pos| pos);
    if pos < k {
        hits.insert(pos, candidate);
        if hits.len() > k {
            hits.truncate(k);
        }
    }
}
