//! A text corpus partitioned by disclosure scope, kept in persistent trees.

use std::collections::BTreeMap;
use std::sync::Arc;

use worth_id::{EntityId, ScopeKey, TableId};
use worth_ptree::{Count, Edit, HeapNodeStore, PTree, Summary};

use crate::disclosure::FieldPolicy;
use crate::facts::{Ability, Rights, RowRef};
use crate::Error;

pub(crate) const FIRST: EntityId = EntityId::new(TableId::new(0), 0, 0);
pub(crate) const LAST: EntityId = EntityId::new(TableId::new(u32::MAX), u64::MAX, u32::MAX);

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
        Self::from_counts(row, counts)
    }

    fn from_counts(row: RowRef, counts: BTreeMap<String, u32>) -> Self {
        let length = counts
            .values()
            .fold(0u32, |sum, count| sum.saturating_add(*count));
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

/// One indexed document as the corpus stores it.
#[derive(Clone, Debug)]
pub(crate) struct Entry {
    pub(crate) length: u32,
    pub(crate) terms: Arc<[(String, u32)]>,
}

impl Entry {
    pub(crate) fn term_frequency(&self, term: &str) -> u32 {
        term_frequency(&self.terms, term)
    }
}

fn term_frequency(terms: &[(String, u32)], term: &str) -> u32 {
    terms
        .binary_search_by(|(probe, _)| probe.as_str().cmp(term))
        .map_or(0, |at| terms[at].1)
}

/// Documents and total length of a key range, so a whole partition's corpus
/// statistics are one range summary.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct CorpusStats {
    pub(crate) documents: u64,
    pub(crate) total_length: u64,
}

impl Summary<(ScopeKey, EntityId), Entry> for CorpusStats {
    fn empty() -> Self {
        Self::default()
    }

    fn entry(_: &(ScopeKey, EntityId), entry: &Entry) -> Self {
        Self {
            documents: 1,
            total_length: u64::from(entry.length),
        }
    }

    fn combine(&self, right: &Self) -> Self {
        Self {
            documents: self.documents.saturating_add(right.documents),
            total_length: self.total_length.saturating_add(right.total_length),
        }
    }
}

/// A BM25 corpus over one text field, partitioned by disclosure scope.
///
/// Every document lives in exactly one partition, so partitions are
/// disjoint. [`rank`](Self::rank) folds a partition's maintained statistics
/// only when the whole partition is visible, folds the exact visible members
/// of a partially visible one, and scores every candidate once against those
/// visible statistics before choosing the top rows. It never merges top lists
/// ranked per partition, and never counts a document the audience cannot see.
#[derive(Clone, Debug)]
pub struct ScopedCorpus {
    pub(crate) needs: Rights,
    pub(crate) documents: PTree<(ScopeKey, EntityId), Entry, CorpusStats>,
    pub(crate) postings: PTree<(ScopeKey, String, EntityId), u32, Count>,
    located: PTree<EntityId, ScopeKey, Count>,
    pub(crate) scopes: PTree<ScopeKey, u64, Count>,
}

impl ScopedCorpus {
    /// An empty corpus over a field disclosed by `text_field`. A row's text
    /// counts only for audiences to whom the field is disclosed; a sealed
    /// secret field cannot be indexed at all.
    pub fn new(text_field: FieldPolicy) -> Result<Self, Error> {
        let needs = match text_field {
            FieldPolicy::Open => Rights::of(&[Ability::Read]),
            FieldPolicy::Sensitive => Rights::of(&[Ability::Read, Ability::ReadSensitive]),
            FieldPolicy::Secret => return Err(Error::SecretFieldNotIndexable),
        };
        Ok(Self {
            needs,
            documents: PTree::new(HeapNodeStore::new()),
            postings: PTree::new(HeapNodeStore::new()),
            located: PTree::new(HeapNodeStore::new()),
            scopes: PTree::new(HeapNodeStore::new()),
        })
    }

    /// Documents indexed.
    pub fn len(&self) -> usize {
        self.documents.len()
    }

    pub fn is_empty(&self) -> bool {
        self.documents.is_empty()
    }

    /// Indexes `document`, replacing whatever its entity held before, in
    /// whichever partition.
    pub fn upsert(&mut self, document: TextDocument) {
        let row = document.row();
        self.remove(row.entity());
        let (scope, entity) = (row.scope(), row.entity());
        let postings = document
            .terms
            .iter()
            .map(|(term, frequency)| Edit::Put((scope, term.clone(), entity), *frequency));
        let Ok(postings) = self.postings.edit_batch(postings);
        self.postings = postings;
        let entry = Entry {
            length: document.length,
            terms: document.terms.into(),
        };
        let Ok(documents) = self.documents.insert((scope, entity), entry);
        let Ok(located) = self.located.insert(entity, scope);
        (self.documents, self.located) = (documents, located);
        self.adjust_scope(scope, 1);
    }

    /// Drops `entity`'s document; `false` when none was indexed.
    pub fn remove(&mut self, entity: EntityId) -> bool {
        let Ok(Some(scope)) = self
            .located
            .get(&entity)
            .map(|found| found.as_deref().copied())
        else {
            return false;
        };
        let Ok(entry) = self.documents.get(&(scope, entity));
        if let Some(entry) = entry {
            let postings = entry
                .terms
                .iter()
                .map(|(term, _)| Edit::Remove((scope, term.clone(), entity)));
            let Ok(postings) = self.postings.edit_batch(postings);
            self.postings = postings;
        }
        let Ok(documents) = self.documents.remove(&(scope, entity));
        let Ok(located) = self.located.remove(&entity);
        (self.documents, self.located) = (documents, located);
        self.adjust_scope(scope, -1);
        true
    }

    fn adjust_scope(&mut self, scope: ScopeKey, change: i64) {
        let Ok(before) = self.scopes.get(&scope);
        let after = before
            .map_or(0, |count| *count)
            .saturating_add_signed(change);
        let Ok(scopes) = match after {
            0 => self.scopes.remove(&scope),
            _ => self.scopes.insert(scope, after),
        };
        self.scopes = scopes;
    }
}
