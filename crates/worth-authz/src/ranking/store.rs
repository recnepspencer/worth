//! Where a corpus keeps its trees: the store bound, persisting them, and
//! reopening them cold from their root handles.

use worth_id::{EntityId, ScopeKey};
use worth_ptree::{Count, NodeStore, PTree, Summary};

use super::corpus::ScopedCorpus;
use super::document::{CorpusEntry, CorpusStats};
use crate::disclosure::FieldPolicy;
use crate::Error;

/// The key of one indexed document: its partition, then its entity.
pub type DocumentKey = (ScopeKey, EntityId);

/// The key of one posting: partition, term, then the document's entity.
pub type PostingKey = (ScopeKey, String, EntityId);

// v2-guard: law-trait
/// A node store holding every tree of a [`ScopedCorpus`], each failing with
/// the one error `E`. Every such store implements it; there is nothing to
/// implement by hand.
pub trait CorpusStore<E>:
    Clone
    + NodeStore<DocumentKey, CorpusEntry, CorpusStats, Error = E>
    + NodeStore<PostingKey, u32, Count, Error = E>
    + NodeStore<EntityId, ScopeKey, Count, Error = E>
    + NodeStore<ScopeKey, u64, Count, Error = E>
{
}

impl<N, E> CorpusStore<E> for N where
    N: Clone
        + NodeStore<DocumentKey, CorpusEntry, CorpusStats, Error = E>
        + NodeStore<PostingKey, u32, Count, Error = E>
        + NodeStore<EntityId, ScopeKey, Count, Error = E>
        + NodeStore<ScopeKey, u64, Count, Error = E>
{
}

type Handle<N, K, V, S> = <N as NodeStore<K, V, S>>::Handle;

/// The root handle of each tree of a flushed corpus, for a manifest to
/// record; `None` for an empty tree.
#[derive(Clone)]
pub struct CorpusRoots<N>
where
    N: NodeStore<DocumentKey, CorpusEntry, CorpusStats>
        + NodeStore<PostingKey, u32, Count>
        + NodeStore<EntityId, ScopeKey, Count>
        + NodeStore<ScopeKey, u64, Count>,
{
    documents: Option<Handle<N, DocumentKey, CorpusEntry, CorpusStats>>,
    postings: Option<Handle<N, PostingKey, u32, Count>>,
    located: Option<Handle<N, EntityId, ScopeKey, Count>>,
    scopes: Option<Handle<N, ScopeKey, u64, Count>>,
}

impl<N, E> CorpusRoots<N>
where
    N: CorpusStore<E> + NodeStore<DocumentKey, CorpusEntry, CorpusStats, Error = E>,
{
    /// The roots a manifest recorded, in [`documents`](Self::documents),
    /// [`postings`](Self::postings), [`located`](Self::located) and
    /// [`scopes`](Self::scopes) order.
    pub fn new(
        documents: Option<Handle<N, DocumentKey, CorpusEntry, CorpusStats>>,
        postings: Option<Handle<N, PostingKey, u32, Count>>,
        located: Option<Handle<N, EntityId, ScopeKey, Count>>,
        scopes: Option<Handle<N, ScopeKey, u64, Count>>,
    ) -> Self {
        Self {
            documents,
            postings,
            located,
            scopes,
        }
    }

    /// The document tree: each document's length and term frequencies.
    pub fn documents(&self) -> Option<&Handle<N, DocumentKey, CorpusEntry, CorpusStats>> {
        self.documents.as_ref()
    }

    /// The posting tree: each term's frequency in each document.
    pub fn postings(&self) -> Option<&Handle<N, PostingKey, u32, Count>> {
        self.postings.as_ref()
    }

    /// The partition each indexed entity lives in.
    pub fn located(&self) -> Option<&Handle<N, EntityId, ScopeKey, Count>> {
        self.located.as_ref()
    }

    /// How many documents each partition holds.
    pub fn scopes(&self) -> Option<&Handle<N, ScopeKey, u64, Count>> {
        self.scopes.as_ref()
    }
}

impl<N, E> ScopedCorpus<N>
where
    N: CorpusStore<E> + NodeStore<DocumentKey, CorpusEntry, CorpusStats, Error = E>,
{
    /// The same corpus with every node built since the last flush persisted,
    /// so each tree's root is a store handle. Already persisted subtrees are
    /// not visited. A persist failure leaves `self` as it was.
    pub fn flush(&self) -> Result<Self, Error<E>> {
        let flushed = || -> Result<Self, E> {
            Ok(Self {
                needs: self.needs,
                documents: self.documents.flush()?,
                postings: self.postings.flush()?,
                located: self.located.flush()?,
                scopes: self.scopes.flush()?,
            })
        };
        flushed().map_err(Error::CorpusStore)
    }

    /// The root handles a manifest records, or `None` while a tree holds
    /// nodes built since the last [`flush`](Self::flush).
    pub fn roots(&self) -> Option<CorpusRoots<N>> {
        Some(CorpusRoots {
            documents: cold_root(&self.documents)?,
            postings: cold_root(&self.postings)?,
            located: cold_root(&self.located)?,
            scopes: cold_root(&self.scopes)?,
        })
    }

    /// The corpus a flush left behind `roots`, over a field disclosed by
    /// `text_field`. Each tree's length and summary come from its root node,
    /// one load per tree; no document is re-indexed and nothing else is
    /// loaded until a read needs it.
    pub fn from_cold_roots(
        text_field: FieldPolicy,
        store: N,
        roots: CorpusRoots<N>,
    ) -> Result<Self, Error<E>> {
        let empty = Self::in_store(text_field, store.clone()).map_err(Error::widen)?;
        let reopened = || -> Result<Self, E> {
            Ok(Self {
                needs: empty.needs,
                documents: reopen(&store, roots.documents)?,
                postings: reopen(&store, roots.postings)?,
                located: reopen(&store, roots.located)?,
                scopes: reopen(&store, roots.scopes)?,
            })
        };
        reopened().map_err(Error::CorpusStore)
    }
}

/// `Some(root)` when `tree` is empty (`None`) or flushed (its handle);
/// `None` while its root is resident.
fn cold_root<K, V, S, N>(tree: &PTree<K, V, S, N>) -> Option<Option<N::Handle>>
where
    K: Ord + Clone,
    V: Clone,
    S: Summary<K, V>,
    N: NodeStore<K, V, S>,
{
    match tree.root_handle() {
        Some(handle) => Some(Some(handle.clone())),
        None if tree.is_empty() => Some(None),
        None => None,
    }
}

/// The tree behind `root`, its length and summary read from the root node.
fn reopen<K, V, S, N>(store: &N, root: Option<N::Handle>) -> Result<PTree<K, V, S, N>, N::Error>
where
    K: Ord + Clone,
    V: Clone,
    S: Summary<K, V>,
    N: NodeStore<K, V, S> + Clone,
{
    let Some(root) = root else {
        return Ok(PTree::new(store.clone()));
    };
    let node = store.load(&root)?;
    let (len, summary) = (node.len(), node.summary().clone());
    Ok(PTree::from_cold_root(store.clone(), root, len, summary))
}
