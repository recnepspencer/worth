//! A text corpus partitioned by disclosure scope, kept in persistent trees
//! over any node store.

use worth_id::{EntityId, ScopeKey, TableId};
use worth_ptree::{Count, Edit, HeapNodeStore, NodeStore, PTree};

use super::document::{CorpusEntry, CorpusStats, TextDocument};
use super::store::{CorpusStore, DocumentKey, PostingKey};
use crate::disclosure::FieldPolicy;
use crate::facts::{Ability, Rights};
use crate::Error;

pub(crate) const FIRST: EntityId = EntityId::new(TableId::new(0), 0, 0);
pub(crate) const LAST: EntityId = EntityId::new(TableId::new(u32::MAX), u64::MAX, u32::MAX);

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

    /// Indexes `document`, replacing whatever its entity held before, in
    /// whichever partition.
    pub fn upsert(&mut self, document: TextDocument) {
        let Ok(next) = self.upserted(document);
        *self = next;
    }

    /// Drops `entity`'s document; `false` when none was indexed.
    pub fn remove(&mut self, entity: EntityId) -> bool {
        let Ok(removed) = self.without(entity);
        removed.map(|next| *self = next).is_some()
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
    /// whichever partition. A store failure leaves the corpus as it was.
    pub fn try_upsert(&mut self, document: TextDocument) -> Result<(), Error<E>> {
        *self = self.upserted(document).map_err(Error::CorpusStore)?;
        Ok(())
    }

    /// Drops `entity`'s document; `false` when none was indexed. A store
    /// failure leaves the corpus as it was.
    pub fn try_remove(&mut self, entity: EntityId) -> Result<bool, Error<E>> {
        match self.without(entity).map_err(Error::CorpusStore)? {
            Some(next) => {
                *self = next;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    /// The corpus with `document` replacing its entity's document.
    fn upserted(&self, document: TextDocument) -> Result<Self, E> {
        let mut next = self
            .without(document.row().entity())?
            .unwrap_or_else(|| self.clone());
        next.insert(document)?;
        Ok(next)
    }

    /// Adds `document`, whose entity holds no document.
    fn insert(&mut self, document: TextDocument) -> Result<(), E> {
        let row = document.row();
        let (scope, entity) = (row.scope(), row.entity());
        let entry = CorpusEntry::from(document);
        let postings = entry
            .terms()
            .iter()
            .map(|(term, frequency)| Edit::Put((scope, term.clone(), entity), *frequency));
        self.postings = self.postings.edit_batch(postings)?;
        self.documents = self.documents.insert((scope, entity), entry)?;
        self.located = self.located.insert(entity, scope)?;
        self.adjust_scope(scope, 1)
    }

    /// The corpus without `entity`'s document, or `None` when it has none.
    fn without(&self, entity: EntityId) -> Result<Option<Self>, E> {
        let Some(scope) = self.located.get(&entity)?.as_deref().copied() else {
            return Ok(None);
        };
        let mut next = self.clone();
        if let Some(entry) = self.documents.get(&(scope, entity))? {
            let postings = entry
                .terms()
                .iter()
                .map(|(term, _)| Edit::Remove((scope, term.clone(), entity)));
            next.postings = next.postings.edit_batch(postings)?;
        }
        next.documents = next.documents.remove(&(scope, entity))?;
        next.located = next.located.remove(&entity)?;
        next.adjust_scope(scope, -1)?;
        Ok(Some(next))
    }

    fn adjust_scope(&mut self, scope: ScopeKey, change: i64) -> Result<(), E> {
        let before = self.scopes.get(&scope)?.as_deref().copied();
        let after = before.unwrap_or(0).saturating_add_signed(change);
        self.scopes = match after {
            0 => self.scopes.remove(&scope)?,
            _ => self.scopes.insert(scope, after)?,
        };
        Ok(())
    }
}

/// The rights a row's text needs before it may count for an audience.
fn needed_rights(text_field: FieldPolicy) -> Result<Rights, Error> {
    match text_field {
        FieldPolicy::Open => Ok(Rights::of(&[Ability::Read])),
        FieldPolicy::Sensitive => Ok(Rights::of(&[Ability::Read, Ability::ReadSensitive])),
        FieldPolicy::Secret => Err(Error::SecretFieldNotIndexable),
    }
}
