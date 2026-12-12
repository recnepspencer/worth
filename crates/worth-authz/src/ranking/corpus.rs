//! A text corpus partitioned by disclosure scope, kept in persistent trees
//! over any node store.

use std::collections::BTreeMap;

use worth_id::{EntityId, ScopeKey, TableId};
use worth_ptree::{Count, Edit, HeapNodeStore, NodeStore, PTree};

use super::document::{CorpusEntry, CorpusStats, TextDocument};
use super::store::{CorpusStore, DocumentKey, PostingKey};
use crate::disclosure::FieldPolicy;
use crate::facts::{Ability, Rights};
use crate::Error;

pub(crate) const FIRST: EntityId = EntityId::new(TableId::new(0), 0, 0);
pub(crate) const LAST: EntityId = EntityId::new(TableId::new(u32::MAX), u64::MAX, u32::MAX);

/// Replace an entity's entire document, including its scope, or drop it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CorpusEdit {
    Upsert(TextDocument),
    Remove(EntityId),
}

/// A BM25 corpus over one text field, partitioned by disclosure scope.
///
/// Every document lives in exactly one partition, so partitions are
/// disjoint. [`rank`](Self::rank) folds a partition's maintained statistics
/// only when the whole partition is visible, folds the exact visible members
/// of a partially visible one, and scores every candidate once against those
/// visible statistics before choosing the top rows. It never merges top lists
/// ranked per partition, and never counts a document the audience cannot see.
///
/// The trees live in a node store `N`: on the heap by default, or in a paged
/// store, where [`flush`](Self::flush) persists them and
/// [`from_cold_roots`](Self::from_cold_roots) reopens them without
/// re-indexing a document.
#[derive(Clone, Debug)]
pub struct ScopedCorpus<N = HeapNodeStore>
where
    N: NodeStore<DocumentKey, CorpusEntry, CorpusStats>
        + NodeStore<PostingKey, u32, Count>
        + NodeStore<EntityId, ScopeKey, Count>
        + NodeStore<ScopeKey, u64, Count>,
{
    pub(crate) needs: Rights,
    pub(crate) documents: PTree<DocumentKey, CorpusEntry, CorpusStats, N>,
    pub(crate) postings: PTree<PostingKey, u32, Count, N>,
    pub(crate) located: PTree<EntityId, ScopeKey, Count, N>,
    pub(crate) scopes: PTree<ScopeKey, u64, Count, N>,
}

impl ScopedCorpus {
    /// An empty heap corpus over a field disclosed by `text_field`. A row's
    /// text counts only for audiences to whom the field is disclosed; a
    /// sealed secret field cannot be indexed at all.
    pub fn new(text_field: FieldPolicy) -> Result<Self, Error> {
        Self::in_store(text_field, HeapNodeStore::new())
    }
}

impl<N, E> ScopedCorpus<N>
where
    N: CorpusStore<E> + NodeStore<DocumentKey, CorpusEntry, CorpusStats, Error = E>,
{
    /// An empty corpus over a field disclosed by `text_field`, keeping its
    /// trees in `store`.
    pub fn in_store(text_field: FieldPolicy, store: N) -> Result<Self, Error> {
        Ok(Self {
            needs: needed_rights(text_field)?,
            documents: PTree::new(store.clone()),
            postings: PTree::new(store.clone()),
            located: PTree::new(store.clone()),
            scopes: PTree::new(store),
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
    /// whichever partition. Only the store can fail (never on the heap), and
    /// a failure leaves the corpus as it was.
    pub fn upsert(&mut self, document: TextDocument) -> Result<(), E> {
        self.edit_batch([CorpusEdit::Upsert(document)])
    }

    /// Drops the document, returning whether the entity was indexed.
    pub fn remove(&mut self, entity: EntityId) -> Result<bool, E> {
        let before = self.len();
        self.edit_batch([CorpusEdit::Remove(entity)])?;
        Ok(self.len() < before)
    }

    /// Apply whole-document replacements in order, publishing all four
    /// trees together. Only the last image per entity affects the result.
    pub fn edit_batch(&mut self, edits: impl IntoIterator<Item = CorpusEdit>) -> Result<(), E> {
        let mut latest = BTreeMap::new();
        for edit in edits {
            let (entity, document) = match edit {
                CorpusEdit::Upsert(doc) => (doc.row().entity(), Some(doc)),
                CorpusEdit::Remove(entity) => (entity, None),
            };
            latest.insert(entity, document);
        }
        self.replace_documents(latest)
    }

    fn replace_documents(
        &mut self,
        latest: BTreeMap<EntityId, Option<TextDocument>>,
    ) -> Result<(), E> {
        let mut documents = Vec::new();
        let mut postings = Vec::new();
        let mut located = Vec::new();
        let mut counts = BTreeMap::<ScopeKey, i64>::new();
        for (entity, document) in latest {
            let old = self.located.get(&entity)?.as_deref().copied();
            if let Some(scope) = old {
                if let Some(entry) = self.documents.get(&(scope, entity))? {
                    postings.extend(
                        entry
                            .terms()
                            .iter()
                            .map(|(term, _)| Edit::Remove((scope, term.clone(), entity))),
                    );
                }
                documents.push(Edit::Remove((scope, entity)));
                *counts.entry(scope).or_default() -= 1;
            }
            if let Some(document) = document {
                let scope = document.row().scope();
                let entry = CorpusEntry::from(document);
                postings.extend(
                    entry.terms().iter().map(|(term, frequency)| {
                        Edit::Put((scope, term.clone(), entity), *frequency)
                    }),
                );
                documents.push(Edit::Put((scope, entity), entry));
                if old != Some(scope) {
                    located.push(Edit::Put(entity, scope));
                }
                *counts.entry(scope).or_default() += 1;
            } else if old.is_some() {
                located.push(Edit::Remove(entity));
            }
        }

        *self = Self {
            needs: self.needs,
            documents: self.documents.edit_batch(documents)?,
            postings: self.postings.edit_batch(postings)?,
            located: self.located.edit_batch(located)?,
            scopes: self.edit_scopes(counts)?,
        };
        Ok(())
    }

    /// Each partition count changes by the net arrivals less departures.
    fn edit_scopes(
        &self,
        counts: BTreeMap<ScopeKey, i64>,
    ) -> Result<PTree<ScopeKey, u64, Count, N>, E> {
        let mut scopes = Vec::new();
        for (scope, change) in counts {
            if change == 0 {
                continue;
            }
            let before = self.scopes.get(&scope)?.map_or(0, |count| *count);
            scopes.push(match before.saturating_add_signed(change) {
                0 => Edit::Remove(scope),
                count => Edit::Put(scope, count),
            });
        }
        self.scopes.edit_batch(scopes)
    }
}

/// The rights a row's text needs before it may count for an audience.
fn needed_rights(text_field: FieldPolicy) -> Result<Rights, Error> {
    match text_field {
        FieldPolicy::Open => Ok(Rights::of(&[Ability::Read])),
        FieldPolicy::Sensitive => Ok(Rights::of(&[Ability::Read, Ability::ReadSensitive])),
        FieldPolicy::Capability(cap) => Ok(Rights::of(&[Ability::Read, Ability::Custom(cap)])),
        FieldPolicy::Secret => Err(Error::SecretFieldNotIndexable),
    }
}
