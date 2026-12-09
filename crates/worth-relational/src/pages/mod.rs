//! Tree nodes on store pages: the concrete `worth_ptree::NodeStore` over
//! `worth_store::PagedNodeStore`.
//!
//! A node is one page of `worth-value` column bytes, or a head page over
//! overflow chunks when it outgrows a page. Every store handle a node
//! carries — a branch's children, a commit's snapshot roots, a spilled
//! value — lives only in the page's link list, in the order the codec
//! visits it, never inside the bytes. So the page table alone knows what a
//! page reaches (the store's reclamation reads exactly that), and a page
//! copies to another store by remapping its links without decoding it.

mod body;
mod cache;
mod codec;
mod node;
mod spill;

use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use worth_ptree::{Node, NodeStore};
use worth_store::{BlobId, BlobStore, PageRef, PagedNodeStore};
use worth_value::BlobRef;

use crate::Error;
use cache::{Ledger, NodeCache};

pub(crate) use body::{read_body, transplant, write_body};
pub(crate) use codec::{put_tree, take_tree, TreeWire};
pub use codec::{Incoming, Outgoing, PageCodec};
pub(crate) use spill::Spilled;

/// The paged trees of one home share this: the store's pages, load and
/// persist counters, and the flush memo of the checkpoint in progress.
#[derive(Clone)]
pub(crate) struct Pages {
    shared: Arc<PagesShared>,
}

struct PagesShared {
    store: PagedNodeStore,
    loads: AtomicU64,
    persists: AtomicU64,
    memo: Mutex<Option<Memo>>,
    decoded: Arc<Ledger>,
    blobs: Option<BlobStore>,
}

/// The share of the store's resident budget decoded nodes may hold.
const DECODED_SHARE: u64 = 4;

/// What one checkpoint already persisted. Leaves and spilled values are
/// remembered by address: the root being checkpointed keeps every one of
/// them alive for the whole pass, and a flush hands the store those very
/// nodes. Branches a flush rebuilds are remembered by content, so a
/// resident subtree shared by many commits is written once.
#[derive(Default)]
struct Memo {
    by_address: BTreeMap<usize, PageRef>,
    by_content: BTreeMap<[u8; 32], PageRef>,
}

/// A memo key: an address that the pass keeps alive, or a content digest.
#[derive(Clone, Copy)]
pub(crate) enum MemoKey {
    Address(usize),
    Content([u8; 32]),
}

impl Pages {
    pub(crate) fn new(store: PagedNodeStore) -> Self {
        Self::build(store, None)
    }

    /// Pages whose trees may read `blobs`, as index extractors do.
    pub(crate) fn with_blobs(store: PagedNodeStore, blobs: BlobStore) -> Self {
        Self::build(store, Some(blobs))
    }

    fn build(store: PagedNodeStore, blobs: Option<BlobStore>) -> Self {
        let budget = store.cache_pool().envelope().cache_bytes() / DECODED_SHARE;
        Self {
            shared: Arc::new(PagesShared {
                decoded: Arc::new(Ledger::new(budget)),
                blobs,
                store,
                loads: AtomicU64::new(0),
                persists: AtomicU64::new(0),
                memo: Mutex::new(None),
            }),
        }
    }

    pub(crate) fn store(&self) -> &PagedNodeStore {
        &self.shared.store
    }

    /// Node loads through every tree of this home so far, whether decoded
    /// afresh or served by a decoded-node cache.
    pub(crate) fn loads(&self) -> u64 {
        self.shared.loads.load(Ordering::Relaxed)
    }

    /// The bytes `blob` refers to.
    pub(crate) fn blob(&self, blob: &BlobRef) -> Result<Vec<u8>, Error> {
        let blobs = self
            .shared
            .blobs
            .as_ref()
            .ok_or(Error::Schema("these pages read no blobs"))?;
        Ok(blobs.read_all(BlobId::from_bytes(blob.chunk_root()))?)
    }

    /// Bytes of decoded nodes every tree of this home keeps.
    pub(crate) fn decoded_bytes(&self) -> u64 {
        self.shared.decoded.held()
    }

    /// Nodes persisted (memo hits excluded) so far.
    pub(crate) fn persists(&self) -> u64 {
        self.shared.persists.load(Ordering::Relaxed)
    }

    /// Runs one checkpoint's flushes with a memo, so what many commits
    /// share is persisted once. The caller holds every tree it flushes for
    /// the whole pass.
    /// The memo is cleared however the pass ends, a panic included.
    pub(crate) fn flushing<R>(&self, pass: impl FnOnce() -> Result<R, Error>) -> Result<R, Error> {
        struct Cleared<'a>(&'a Pages);
        impl Drop for Cleared<'_> {
            fn drop(&mut self) {
                *self.0.memo() = None;
            }
        }
        *self.memo() = Some(Memo::default());
        let _cleared = Cleared(self);
        pass()
    }

    fn memo(&self) -> MutexGuard<'_, Option<Memo>> {
        self.shared
            .memo
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn remembered(&self, key: MemoKey) -> Option<PageRef> {
        let memo = self.memo();
        let memo = memo.as_ref()?;
        match key {
            MemoKey::Address(at) => memo.by_address.get(&at).copied(),
            MemoKey::Content(digest) => memo.by_content.get(&digest).copied(),
        }
    }

    pub(crate) fn remember(&self, key: MemoKey, page: PageRef) {
        if let Some(memo) = self.memo().as_mut() {
            match key {
                MemoKey::Address(at) => memo.by_address.insert(at, page),
                MemoKey::Content(digest) => memo.by_content.insert(digest, page),
            };
        }
    }

    fn loaded(&self) {
        self.shared.loads.fetch_add(1, Ordering::Relaxed);
    }

    fn persisted(&self) {
        self.shared.persists.fetch_add(1, Ordering::Relaxed);
    }
}

/// `worth_ptree::NodeStore` over `worth_store::PagedNodeStore`: nodes are
/// encoded with their keys', values' and summaries' [`PageCodec`]s.
///
/// A loaded node is decoded from the store's cached page bytes once and
/// kept, by page, in this store's decoded-node cache, which every clone
/// shares; all the caches of a home stay within a quarter of the store's
/// resident budget, the rest of which is `worth-store`'s frame cache. A
/// page that fails its checksum, names a reused slot or does not
/// decode refuses the read with [`Error::Store`] or [`Error::Corrupt`];
/// it never reads as an absent row.
pub struct PagedTreeStore<K, V, S> {
    pages: Pages,
    decoded: Arc<NodeCache<K, V, S>>,
    types: PhantomData<fn() -> (K, V, S)>,
}

impl<K, V, S> Clone for PagedTreeStore<K, V, S> {
    fn clone(&self) -> Self {
        Self {
            pages: self.pages.clone(),
            decoded: self.decoded.clone(),
            types: PhantomData,
        }
    }
}

impl<K, V, S> PagedTreeStore<K, V, S>
where
    K: Send + Sync + 'static,
    V: Send + Sync + 'static,
    S: Send + Sync + 'static,
{
    /// Trees over `store`'s pages.
    pub fn new(store: PagedNodeStore) -> Self {
        Self::over(&Pages::new(store))
    }

    pub(crate) fn over(pages: &Pages) -> Self {
        Self {
            pages: pages.clone(),
            decoded: NodeCache::new(&pages.shared.decoded),
            types: PhantomData,
        }
    }
}

impl<K, V, S> PagedTreeStore<K, V, S> {
    /// Nodes loaded through this store and every store sharing its pages.
    pub fn loads(&self) -> u64 {
        self.pages.loads()
    }

    /// Nodes written through this store and every store sharing its pages.
    pub fn persists(&self) -> u64 {
        self.pages.persists()
    }

    /// Bytes of decoded nodes this store and every store sharing its
    /// pages keep.
    pub fn decoded_bytes(&self) -> u64 {
        self.pages.decoded_bytes()
    }
}

impl<K, V, S> NodeStore<K, V, S> for PagedTreeStore<K, V, S>
where
    K: PageCodec + Ord,
    V: PageCodec,
    S: PageCodec + worth_ptree::Summary<K, V>,
{
    type Handle = PageRef;
    type Error = Error;

    fn load(&self, handle: &PageRef) -> Result<Arc<Node<K, V, S, PageRef>>, Error> {
        self.pages.loaded();
        if let Some(node) = self.decoded.get(*handle) {
            return Ok(node);
        }
        let (node, body) = node::load(&self.pages, *handle)?;
        Ok(self.decoded.keep(*handle, node, body))
    }

    fn persist(&self, node: &Node<K, V, S, PageRef>) -> Result<PageRef, Error>
    where
        K: Clone,
        V: Clone,
        S: Clone,
    {
        node::persist(&self.pages, node)
    }
}
