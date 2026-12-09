//! BM25 ranking against the statistics of the visible corpus only.

use std::collections::{BTreeMap, BTreeSet};

use worth_id::{EntityId, ScopeKey};
use worth_value::CanonicalF64;

use super::corpus::{ScopedCorpus, FIRST, LAST};
use super::ln::ln;
use crate::disclosure::Disclosure;
use crate::facts::RowRef;
use crate::rebac::PartitionAccess;
use crate::Error;

const K1: f64 = 1.2;
const B: f64 = 0.75;

/// One ranked row and its BM25 score.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct RankedRow {
    row: RowRef,
    score: CanonicalF64,
}

impl RankedRow {
    pub fn row(&self) -> RowRef {
        self.row
    }

    pub fn score(&self) -> CanonicalF64 {
        self.score
    }
}

/// Statistics and candidates folded from the visible documents.
struct VisibleCorpus<'q> {
    terms: Vec<&'q str>,
    documents: u64,
    total_length: u64,
    document_frequency: Vec<u64>,
    /// Each candidate's length and per-term frequency.
    candidates: BTreeMap<RowRef, (u32, Vec<u32>)>,
}

impl ScopedCorpus {
    /// The `limit` best visible rows for `query`, best first; ties go to the
    /// lower row reference.
    ///
    /// Repeated query terms count once. Documents the audience cannot see
    /// contribute nothing: not a candidate, not a document count, not a
    /// length, not a term frequency.
    pub fn rank(
        &self,
        query: &[&str],
        disclosure: &Disclosure<'_>,
        limit: usize,
    ) -> Result<Vec<RankedRow>, Error> {
        if limit == 0 {
            return Err(Error::ZeroLimit);
        }
        let terms: BTreeSet<&str> = query.iter().copied().collect();
        let mut visible = VisibleCorpus {
            document_frequency: vec![0; terms.len()],
            terms: terms.into_iter().collect(),
            documents: 0,
            total_length: 0,
            candidates: BTreeMap::new(),
        };
        for Ok((scope, _)) in self.scopes.iter() {
            match disclosure.partition_access(scope, self.needs) {
                PartitionAccess::Whole => self.fold_whole_partition(scope, &mut visible),
                PartitionAccess::PerRow => {
                    self.fold_visible_rows(scope, disclosure, &mut visible)?
                }
                PartitionAccess::Hidden => {}
            }
        }
        Ok(visible.top(limit))
    }

    /// A wholly visible partition: its maintained summaries are exactly its
    /// visible statistics.
    fn fold_whole_partition(&self, scope: ScopeKey, visible: &mut VisibleCorpus<'_>) {
        let Ok(stats) = self
            .documents
            .range_summary(&(scope, FIRST)..=&(scope, LAST));
        visible.documents += stats.documents;
        visible.total_length += stats.total_length;
        for (at, &term) in visible.terms.iter().enumerate() {
            let (low, high) = (
                (scope, term.to_owned(), FIRST),
                (scope, term.to_owned(), LAST),
            );
            let Ok(frequency) = self.postings.range_summary(&low..=&high);
            visible.document_frequency[at] += frequency.get();
            let candidates = &mut visible.candidates;
            let term_count = visible.document_frequency.len();
            let Ok(_entered) = self.postings.visit(
                low..=high,
                |_| true,
                |(_, _, entity), &frequency| {
                    let Ok(entry) = self.documents.get(&(scope, *entity));
                    let length = entry.map_or(0, |entry| entry.length);
                    let row = RowRef::new(*entity, scope);
                    let candidate = candidates
                        .entry(row)
                        .or_insert_with(|| (length, vec![0; term_count]));
                    candidate.1[at] = frequency;
                },
            );
        }
    }

    /// A partly visible partition: decide every row, and fold only the
    /// visible ones.
    fn fold_visible_rows(
        &self,
        scope: ScopeKey,
        disclosure: &Disclosure<'_>,
        visible: &mut VisibleCorpus<'_>,
    ) -> Result<(), Error> {
        let mut members: Vec<EntityId> = Vec::new();
        let Ok(_entered) = self.documents.visit(
            (scope, FIRST)..=(scope, LAST),
            |_| true,
            |(_, entity), _| members.push(*entity),
        );
        for entity in members {
            let row = RowRef::new(entity, scope);
            if !disclosure.rights(row)?.covers(self.needs) {
                continue;
            }
            let Ok(Some(entry)) = self.documents.get(&(scope, entity)) else {
                continue;
            };
            visible.documents += 1;
            visible.total_length += u64::from(entry.length);
            let frequencies: Vec<u32> = visible
                .terms
                .iter()
                .map(|term| entry.term_frequency(term))
                .collect();
            for (at, &frequency) in frequencies.iter().enumerate() {
                visible.document_frequency[at] += u64::from(frequency > 0);
            }
            if frequencies.iter().any(|&frequency| frequency > 0) {
                visible.candidates.insert(row, (entry.length, frequencies));
            }
        }
        Ok(())
    }
}

impl VisibleCorpus<'_> {
    /// Scores every candidate against the visible statistics, then keeps the
    /// best `limit`.
    fn top(self, limit: usize) -> Vec<RankedRow> {
        if self.documents == 0 || self.total_length == 0 {
            return Vec::new();
        }
        let documents = self.documents as f64;
        let average_length = self.total_length as f64 / documents;
        let idf: Vec<f64> = self
            .document_frequency
            .iter()
            .map(|&frequency| {
                let frequency = frequency as f64;
                ln(1.0 + (documents - frequency + 0.5) / (frequency + 0.5))
            })
            .collect();
        let mut ranked: Vec<RankedRow> = self
            .candidates
            .into_iter()
            .map(|(row, (length, frequencies))| {
                let norm = K1 * (1.0 - B + B * f64::from(length) / average_length);
                let score = frequencies
                    .iter()
                    .zip(&idf)
                    .filter(|(frequency, _)| **frequency > 0)
                    .map(|(&frequency, &idf)| {
                        let frequency = f64::from(frequency);
                        idf * frequency * (K1 + 1.0) / (frequency + norm)
                    })
                    .fold(0.0, |sum, term| sum + term);
                RankedRow {
                    row,
                    score: CanonicalF64::from_f64(score),
                }
            })
            .collect();
        ranked.sort_by(|left, right| right.score.cmp(&left.score).then(left.row.cmp(&right.row)));
        ranked.truncate(limit);
        ranked
    }
}
