//! What the corpus indexes: one row's terms, as given and as stored, and
//! the statistics a range of stored documents sums to.

use std::collections::BTreeMap;
use std::sync::Arc;

use worth_ptree::Summary;

use super::store::DocumentKey;
use crate::facts::RowRef;

/// The terms of one row's indexed text field.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TextDocument {
    row: RowRef,
    terms: Vec<(String, u32)>,
    length: u32,
}

impl TextDocument {
    /// A document holding `tokens`, in any order and with repeats.
    pub fn new<T: AsRef<str>>(row: RowRef, tokens: impl IntoIterator<Item = T>) -> Self {
        let mut counts = BTreeMap::<String, u32>::new();
        for token in tokens {
            let count = counts.entry(token.as_ref().to_owned()).or_default();
            *count = count.saturating_add(1);
        }
        let length = total_length(counts.values());
        Self {
            row,
            terms: counts.into_iter().collect(),
            length,
        }
    }

    pub fn row(&self) -> RowRef {
        self.row
    }

    /// Tokens in the document.
    pub fn length(&self) -> u32 {
        self.length
    }

    pub fn term_frequency(&self, term: &str) -> u32 {
        term_frequency(&self.terms, term)
    }
}

/// One indexed document as the corpus stores it: its length and its term
/// frequencies, ascending by term. A paged store encodes it through
/// [`terms`](Self::terms) and decodes it through
/// [`from_terms`](Self::from_terms).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CorpusEntry {
    pub(crate) length: u32,
    terms: Arc<[(String, u32)]>,
}

impl CorpusEntry {
    /// The entry holding `terms`, in any order; a repeated term sums its
    /// frequencies, and the length is the sum of every frequency.
    pub fn from_terms(terms: impl IntoIterator<Item = (String, u32)>) -> Self {
        let mut counts = BTreeMap::<String, u32>::new();
        for (term, frequency) in terms {
            let count = counts.entry(term).or_default();
            *count = count.saturating_add(frequency);
        }
        let length = total_length(counts.values());
        Self {
            length,
            terms: counts.into_iter().collect(),
        }
    }

    /// Tokens in the document.
    pub fn length(&self) -> u32 {
        self.length
    }

    /// Each distinct term and its frequency, ascending by term.
    pub fn terms(&self) -> &[(String, u32)] {
        &self.terms
    }

    pub fn term_frequency(&self, term: &str) -> u32 {
        term_frequency(&self.terms, term)
    }
}

impl From<TextDocument> for CorpusEntry {
    fn from(document: TextDocument) -> Self {
        Self {
            length: document.length,
            terms: document.terms.into(),
        }
    }
}

/// Documents and total length of a key range, so a whole partition's corpus
/// statistics are one range summary. A paged store encodes it as its two
/// counts.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CorpusStats {
    pub(crate) documents: u64,
    pub(crate) total_length: u64,
}

impl CorpusStats {
    pub const fn new(documents: u64, total_length: u64) -> Self {
        Self {
            documents,
            total_length,
        }
    }

    pub const fn documents(self) -> u64 {
        self.documents
    }

    /// Tokens across the documents.
    pub const fn total_length(self) -> u64 {
        self.total_length
    }
}

impl Summary<DocumentKey, CorpusEntry> for CorpusStats {
    fn empty() -> Self {
        Self::default()
    }

    fn entry(_: &DocumentKey, entry: &CorpusEntry) -> Self {
        Self::new(1, u64::from(entry.length))
    }

    fn combine(&self, right: &Self) -> Self {
        Self::new(
            self.documents.saturating_add(right.documents),
            self.total_length.saturating_add(right.total_length),
        )
    }
}

fn total_length<'c>(counts: impl Iterator<Item = &'c u32>) -> u32 {
    counts.fold(0u32, |sum, count| sum.saturating_add(*count))
}

fn term_frequency(terms: &[(String, u32)], term: &str) -> u32 {
    terms
        .binary_search_by(|(probe, _)| probe.as_str().cmp(term))
        .ok()
        .and_then(|at| terms.get(at))
        .map_or(0, |(_, count)| *count)
}
