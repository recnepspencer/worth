//! Quantized integer BM25 scoring, bounded `Copy + Eq` block summaries, and
//! sound branch-and-bound top-k ranked reads
//! (`proofs/lean/managed_multikey_index/ManagedMultikeyIndex/{BM25,TopK,TopKBM25}.lean`).
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

use super::posting_index::MultikeyPostingIndex;
use super::posting_tree::{PostingNode, PostingTree};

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
    let num = (total_docs as u128)
        .saturating_mul(2)
        .saturating_add(1)
        .saturating_mul(100);
    let den = (df as u128).saturating_mul(2).saturating_add(1);
    min_u64(num / den)
}

/// Quantized integer BM25 TF saturation (`k1 = 1.2`, `b = 0.75`, `BM25.lean: tfNormQuant`).
pub const fn tf_norm_quant(tf: u64, doc_len: u64, avg_doc_len: u64) -> u64 {
    let avg = if avg_doc_len == 0 {
        1
    } else {
        avg_doc_len as u128
    };
    let product = avg * tf as u128;
    let length_penalty = 12 * avg + 36 * doc_len as u128;
    if let Some(numerator) = product.checked_mul(8800) {
        return (numerator / (40 * product + length_penalty)) as u64;
    }

    // Compare q * (40 * product + length_penalty) <= 8800 * product
    // without rounding or overflowing the full products.
    let mut lower = 0;
    let mut upper = 221;
    while lower + 1 < upper {
        let q = (lower + upper) / 2;
        match product.checked_mul(8800 - 40 * q) {
            Some(rhs) if rhs < q * length_penalty => upper = q,
            _ => lower = q,
        }
    }
    lower as u64
}

const fn min_u64(value: u128) -> u64 {
    if value > u64::MAX as u128 {
        u64::MAX
    } else {
        value as u64
    }
}

/// Quantized integer BM25 contribution of one term (`BM25.lean: bm25TermScore`).
pub const fn bm25_term_score(tf: u64, doc_len: u64, stats: Bm25CorpusStats, term_df: u64) -> u64 {
    let idf = idf_quant(stats.total_docs, term_df) as u128;
    let norm = tf_norm_quant(tf, doc_len, stats.avg_doc_len) as u128;
    min_u64(idf * norm / 100)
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

/// Block-max top-k over one complete, already disclosed Source image.
/// The root supplies corpus statistics and per-term DF. The frontier starts
/// with one subtree per query term; expanding a bound never reads its postings.
/// Once the best remaining bound is below the threshold, all remaining
/// subtrees are skipped. Equality must be visited for the stable row tiebreak.
pub fn top_k_bm25<K: Ord + Clone, R: Copy + Ord, E>(
    index: &MultikeyPostingIndex<K, R>,
    query_keys: &[K],
    k: usize,
    mut checkpoint: impl FnMut(u64) -> Result<(), E>,
) -> Result<TopKResult<R>, E> {
    let stats = index.corpus_stats();
    let mut result = TopKResult {
        hits: Vec::new(),
        stats,
        blocks_visited: 0,
        blocks_pruned: 0,
    };
    if k == 0 || stats.total_docs == 0 {
        return Ok(result);
    }

    let mut unique = BTreeSet::new();
    for key in query_keys {
        checkpoint(1)?;
        unique.insert(key);
    }
    let mut terms = Vec::new();
    for key in unique {
        checkpoint(1)?;
        if let Some(root) = index.postings.get(key) {
            terms.push(root.as_ref());
            result.blocks_pruned += root.block_count;
        }
    }

    let mut frontier = BinaryHeap::new();
    for (term, root) in terms.iter().enumerate() {
        let bound = combined_bound(&terms, term, root, stats, &mut checkpoint)?;
        frontier.push(Frontier { bound, term, root });
    }
    let mut scored = BTreeSet::new();
    let mut hits = BinaryHeap::<RankedHit<R>>::new();
    while let Some(Frontier { bound, term, root }) = frontier.pop() {
        checkpoint(1)?;
        if hits.len() == k
            && hits
                .peek()
                .is_some_and(|&Reverse((score, _))| bound < score)
        {
            break;
        }
        match &root.node {
            PostingNode::Branch(children) => {
                for child in children {
                    let bound = combined_bound(&terms, term, child, stats, &mut checkpoint)?;
                    frontier.push(Frontier {
                        bound,
                        term,
                        root: child,
                    });
                }
            }
            PostingNode::Leaf(block) => {
                result.blocks_pruned -= 1;
                result.blocks_visited += 1;
                for entry in &block.entries {
                    checkpoint(1)?;
                    if scored.insert(entry.row_id) {
                        let score =
                            score_row(&terms, entry.row_id, entry.doc_len, stats, &mut checkpoint)?;
                        if score > 0 {
                            insert_top_k(&mut hits, Reverse((score, Reverse(entry.row_id))), k);
                        }
                    }
                }
            }
        }
    }
    result.hits = hits
        .into_sorted_vec()
        .into_iter()
        .map(|Reverse((score, Reverse(row_id)))| ScoredRow { row_id, score })
        .collect();
    Ok(result)
}

fn combined_bound<R: Copy + Ord, E>(
    terms: &[&PostingTree<R>],
    own_term: usize,
    root: &PostingTree<R>,
    stats: Bm25CorpusStats,
    checkpoint: &mut impl FnMut(u64) -> Result<(), E>,
) -> Result<u64, E> {
    let mut sum = 0u64;
    for (term, other) in terms.iter().enumerate() {
        let summary = if term == own_term {
            root.summary
        } else {
            other.overlapping_summary(root.bounds, checkpoint)?
        };
        sum = sum.saturating_add(block_bm25_upper_bound(
            summary,
            stats,
            other.summary.doc_count,
        ));
    }
    Ok(sum)
}

fn score_row<R: Copy + Ord, E>(
    terms: &[&PostingTree<R>],
    row: R,
    doc_len: u64,
    stats: Bm25CorpusStats,
    checkpoint: &mut impl FnMut(u64) -> Result<(), E>,
) -> Result<u64, E> {
    let mut score = 0u64;
    for root in terms {
        if let Some(entry) = root.find(row, checkpoint)? {
            score = score.saturating_add(bm25_term_score(
                entry.tf,
                doc_len,
                stats,
                root.summary.doc_count,
            ));
        }
    }
    Ok(score)
}

struct Frontier<'a, R> {
    bound: u64,
    term: usize,
    root: &'a PostingTree<R>,
}

impl<R: Copy + Ord> Ord for Frontier<'_, R> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (self.bound, Reverse(self.term), Reverse(self.root.bounds)).cmp(&(
            other.bound,
            Reverse(other.term),
            Reverse(other.root.bounds),
        ))
    }
}

impl<R: Copy + Ord> PartialOrd for Frontier<'_, R> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl<R: Copy + Ord> PartialEq for Frontier<'_, R> {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl<R: Copy + Ord> Eq for Frontier<'_, R> {}

// The least competitive hit is the heap head, including the row tiebreak.
type RankedHit<R> = Reverse<(u64, Reverse<R>)>;

fn insert_top_k<R: Ord>(hits: &mut BinaryHeap<RankedHit<R>>, candidate: RankedHit<R>, k: usize) {
    if hits.len() < k {
        hits.push(candidate);
    } else if let Some(mut worst) = hits.peek_mut()
        && candidate < *worst
    {
        *worst = candidate;
    }
}
