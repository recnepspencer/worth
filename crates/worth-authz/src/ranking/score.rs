//! BM25 ranking against the statistics of the visible corpus only.

use std::collections::{BTreeMap, BTreeSet};

use worth_id::{EntityId, ScopeKey};
use worth_value::CanonicalF64;

use worth_ptree::NodeStore;

use super::corpus::{ScopedCorpus, FIRST, LAST};
use super::document::{CorpusEntry, CorpusStats};
use super::ln::ln;
use super::store::{CorpusStore, DocumentKey};
use crate::disclosure::Disclosure;
use crate::facts::RowRef;
use crate::rebac::PartitionAccess;
use crate::{Error, StoreFault};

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

impl<N, E> ScopedCorpus<N>
where
    N: CorpusStore<E> + NodeStore<DocumentKey, CorpusEntry, CorpusStats, Error = E>,
{
    /// The `limit` best visible rows for `query`, best first; ties go to the
    /// lower entity ID.
    ///
    /// Repeated query terms count once. Documents the audience cannot see
    /// contribute nothing: not a candidate, not a document count, not a
    /// length, not a term frequency.
    pub fn rank(
        &self,
        query: &[&str],
        disclosure: &Disclosure<'_>,
        limit: usize,
    ) -> Result<Vec<RankedRow>, StoreFault<E>> {
        if limit == 0 {
            return Err(StoreFault::Domain(Error::ZeroLimit));
        }
        let mut visible = VisibleCorpus::for_query(query);
        let scopes = self
            .scopes
            .iter()
            .map(|entry| entry.map(|(scope, _)| scope));
        let scopes: Vec<ScopeKey> = scopes
            .collect::<Result<_, E>>()
            .map_err(StoreFault::Storage)?;
        for scope in scopes {
            match disclosure.partition_access(scope, self.needs) {
                PartitionAccess::Whole => self
                    .fold_whole_partition(scope, &mut visible)
                    .map_err(StoreFault::Storage)?,
                PartitionAccess::PerRow => {
                    self.fold_visible_rows(scope, disclosure, &mut visible)?
                }
                PartitionAccess::Hidden => {}
            }
        }
        Ok(visible.top(limit)?)
    }

    /// A wholly visible partition: its maintained summaries are exactly its
    /// visible statistics.
    fn fold_whole_partition(
        &self,
        scope: ScopeKey,
        visible: &mut VisibleCorpus<'_>,
    ) -> Result<(), E> {
        let stats = self
            .documents
            .range_summary(&(scope, FIRST)..=&(scope, LAST))?;
        visible.documents += stats.documents();
        visible.total_length += stats.total_length();
        let term_count = visible.document_frequency.len();
        let per_term = visible
            .terms
            .iter()
            .zip(visible.document_frequency.iter_mut());
        for (at, (&term, document_frequency)) in per_term.enumerate() {
            let (low, high) = (
                (scope, term.to_owned(), FIRST),
                (scope, term.to_owned(), LAST),
            );
            *document_frequency += self.postings.range_summary(&low..=&high)?.get();
            let mut postings = Vec::new();
            self.postings.visit(
                low..=high,
                |_| true,
                |(_, _, entity), &frequency| postings.push((*entity, frequency)),
            )?;
            for (entity, frequency) in postings {
                let length = self
                    .documents
                    .get(&(scope, entity))?
                    .map_or(0, |entry| entry.length());
                let candidate = visible
                    .candidates
                    .entry(RowRef::new(entity, scope))
                    .or_insert_with(|| (length, vec![0; term_count]));
                // Every candidate holds `term_count` slots, one per query term,
                // and `at` enumerates those terms: the slot always exists.
                if let Some(slot) = candidate.1.get_mut(at) {
                    *slot = frequency;
                }
            }
        }
        Ok(())
    }

    /// A partly visible partition: decide every row, and fold only the
    /// visible ones.
    fn fold_visible_rows(
        &self,
        scope: ScopeKey,
        disclosure: &Disclosure<'_>,
        visible: &mut VisibleCorpus<'_>,
    ) -> Result<(), StoreFault<E>> {
        let mut members: Vec<EntityId> = Vec::new();
        self.documents
            .visit(
                (scope, FIRST)..=(scope, LAST),
                |_| true,
                |(_, entity), _| members.push(*entity),
            )
            .map_err(StoreFault::Storage)?;
        for entity in members {
            let row = RowRef::new(entity, scope);
            if !disclosure.allows(row, self.needs)? {
                continue;
            }
            let Some(entry) = self
                .documents
                .get(&(scope, entity))
                .map_err(StoreFault::Storage)?
            else {
                continue;
            };
            visible.fold_document(row, &entry);
        }
        Ok(())
    }
}

impl<'q> VisibleCorpus<'q> {
    /// Nothing folded yet for `query`, its repeated terms counted once.
    fn for_query(query: &[&'q str]) -> Self {
        let terms: BTreeSet<&str> = query.iter().copied().collect();
        Self {
            document_frequency: vec![0; terms.len()],
            terms: terms.into_iter().collect(),
            documents: 0,
            total_length: 0,
            candidates: BTreeMap::new(),
        }
    }

    /// Counts one visible document, and keeps it as a candidate when it
    /// holds a query term.
    fn fold_document(&mut self, row: RowRef, entry: &CorpusEntry) {
        self.documents += 1;
        self.total_length += u64::from(entry.length());
        let frequencies: Vec<u32> = self
            .terms
            .iter()
            .map(|term| entry.term_frequency(term))
            .collect();
        for (document_frequency, &frequency) in self.document_frequency.iter_mut().zip(&frequencies)
        {
            *document_frequency += u64::from(frequency > 0);
        }
        if frequencies.iter().any(|&frequency| frequency > 0) {
            self.candidates.insert(row, (entry.length(), frequencies));
        }
    }

    /// Scores every candidate against the visible statistics, then keeps the
    /// best `limit`.
    fn top(self, limit: usize) -> Result<Vec<RankedRow>, Error> {
        if self.documents == 0 || self.total_length == 0 {
            return Ok(Vec::new());
        }
        let documents = count_to_f64(self.documents);
        let average_length = count_to_f64(self.total_length) / documents;
        let idf: Vec<f64> = self
            .document_frequency
            .iter()
            .map(|&frequency| {
                let frequency = count_to_f64(frequency);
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
                Ok(RankedRow {
                    row,
                    score: CanonicalF64::from_f64(score)
                        .map_err(|error| Error::Expression(error.to_string()))?,
                })
            })
            .collect::<Result<_, Error>>()?;
        // Equal scores rank by entity, never by the scope that holds them.
        ranked.sort_by(|left, right| {
            (right.score.cmp(&left.score)).then(left.row.entity().cmp(&right.row.entity()))
        });
        ranked.truncate(limit);
        Ok(ranked)
    }
}

/// `count` rounded to the nearest `f64`, ties to even: both halves convert
/// exactly, and their single sum rounds once, as IEEE-754 integer conversion
/// does.
fn count_to_f64(count: u64) -> f64 {
    let [b0, b1, b2, b3, b4, b5, b6, b7] = count.to_le_bytes();
    let low = u32::from_le_bytes([b0, b1, b2, b3]);
    let high = u32::from_le_bytes([b4, b5, b6, b7]);
    f64::from(high) * 4_294_967_296.0 + f64::from(low)
}
