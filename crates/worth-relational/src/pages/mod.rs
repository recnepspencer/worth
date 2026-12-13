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
mod inspect;
mod node;
mod security;
mod spill;

use std::collections::{BTreeMap, BTreeSet};
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use worth_ptree::{Eviction, Node, NodeStore};
use worth_store::{BlobId, BlobStore, PageRef, PagedNodeStore, RecoveryReader, RootPin, Store};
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
    audit: Option<Arc<inspect::Audit>>,
}

// Cold nodes built during replay keep their reader. The successful Store
// open supplies the only write handles, shared by the same trees.
enum Backing {
    Standalone(PagedNodeStore),
    Home {
        reader: RecoveryReader,
        writers: OnceLock<(PagedNodeStore, BlobStore)>,
    },
}

// Weak requests for readers of the checkpoint being opened. Only the
// manifest pin can release their resident roots, never a page write.
type PendingReader = Box<dyn FnOnce(&Pages, Arc<RootPin>) + Send>;

struct PagesShared {
    backing: Backing,
    loads: AtomicU64,
    rows: AtomicU64,
    persists: AtomicU64,
    memo: Mutex<Option<Memo>>,
    readers: Mutex<Vec<PendingReader>>,
    decoded: Arc<Ledger>,
}

/// The share of the store's resident budget decoded nodes may hold.
const DECODED_SHARE: u64 = 4;

/// What one checkpoint already persisted, by content: the digest of a
/// page's body and links. A pass builds and drops trees as it goes (each
/// live branch's derived parts, each branch it rebuilds), so an address
/// it saw may name a different node later in the same pass; a content
/// digest names one page whatever allocated it, and a subtree or value
/// shared by many commits is still written once.
#[derive(Default)]
struct Memo {
    by_content: BTreeMap<[u8; 32], PageRef>,
    // Only coalesce notifications. Queued Weak references prevent reuse
    // of these addresses. Persisted page identity always comes from content.
    scheduled: BTreeSet<usize>,
}

impl Pages {
    pub(crate) fn new(store: PagedNodeStore) -> Self {
        let bytes = store.cache_pool().envelope().cache_bytes();
        Self::build(Backing::Standalone(store), bytes)
    }

    pub(crate) fn recovering(reader: RecoveryReader) -> Self {
        let bytes = reader.cache_bytes();
        Self::build(
            Backing::Home {
                reader,
                writers: OnceLock::new(),
            },
            bytes,
        )
    }

    fn build(backing: Backing, bytes: u64) -> Self {
        Self {
            audit: None,
            shared: Arc::new(PagesShared {
                decoded: Arc::new(Ledger::new(bytes / DECODED_SHARE)),
                backing,
                loads: AtomicU64::new(0),
                rows: AtomicU64::new(0),
                persists: AtomicU64::new(0),
                memo: Mutex::new(None),
                readers: Mutex::default(),
            }),
        }
    }

    pub(crate) fn activate(&self, store: &Store) -> Result<(), Error> {
        let Backing::Home { writers, .. } = &self.shared.backing else {
            return Err(Error::Schema("standalone tree has no home"));
        };
        writers
            .set((store.pages().clone(), store.blobs().clone()))
            .map_err(|_| Error::Schema("home pages already active"))
    }

    pub(crate) fn writer(&self) -> Result<&PagedNodeStore, Error> {
        match &self.shared.backing {
            Backing::Standalone(store) => Ok(store),
            Backing::Home { writers, .. } => writers
                .get()
                .map(|(store, _)| store)
                .ok_or(Error::Schema("cannot persist during recovery")),
        }
    }

    fn read(&self, page: PageRef) -> Result<Arc<[u8]>, Error> {
        Ok(match &self.shared.backing {
            Backing::Standalone(store) => store.read(page)?,
            Backing::Home { reader, .. } => reader.read(page)?,
        })
    }

    fn children(&self, page: PageRef) -> Result<Vec<PageRef>, Error> {
        Ok(match &self.shared.backing {
            Backing::Standalone(store) => store.children(page)?,
            Backing::Home { reader, .. } => reader.children(page)?,
        })
    }

    fn readers(&self) -> MutexGuard<'_, Vec<PendingReader>> {
        self.shared
            .readers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Only opening the published manifest calls this. A second pin,
    /// shared by all pre-checkpoint snapshots, keeps the same reach alive
    /// even after the new live root moves on. Acquire both before switching
    /// any reader. A checkpoint paused in writeback still serves hot reads.
    pub(crate) fn pin_root(&self, page: PageRef) -> Result<RootPin, Error> {
        let manifest = self.pin(page)?;
        let readers = std::mem::take(&mut *self.readers());
        if !readers.is_empty() {
            let pin = Arc::new(self.pin(page)?);
            for install in readers {
                install(self, pin.clone());
            }
        }
        Ok(manifest)
    }

    fn pin(&self, page: PageRef) -> Result<RootPin, Error> {
        Ok(match &self.shared.backing {
            Backing::Standalone(store) => store.pin_root(page)?,
            Backing::Home { reader, .. } => reader.pin_root(page)?,
        })
    }

    /// Node loads through every tree of this home so far, whether decoded
    /// afresh or served by a decoded-node cache.
    pub(crate) fn loads(&self) -> u64 {
        self.shared.loads.load(Ordering::Relaxed)
    }

    /// The bytes `blob` refers to.
    pub(crate) fn blob(&self, blob: &BlobRef) -> Result<Vec<u8>, Error> {
        let id = BlobId::from_bytes(blob.chunk_root());
        match &self.shared.backing {
            Backing::Standalone(_) => Ok(self
                .audit
                .as_ref()
                .and_then(|a| a.blobs.as_ref())
                .ok_or(Error::Schema("these pages read no blobs"))?
                .read_all(id)?),
            Backing::Home { reader, writers } => Ok(match writers.get() {
                Some((_, blobs)) => blobs.read_all(id)?,
                None => reader.read_blob(id)?,
            }),
        }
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
    /// share is persisted once. The memo keys on content, so a tree the
    /// pass builds and drops (a branch's derived parts) may free nodes
    /// whose addresses a later tree reuses without a wrong hit.
    /// The memo is cleared however the pass ends, a panic included.
    pub(crate) fn flushing<R>(&self, pass: impl FnOnce() -> Result<R, Error>) -> Result<R, Error> {
        struct Cleared<'a>(&'a Pages);
        impl Drop for Cleared<'_> {
            fn drop(&mut self) {
                *self.0.memo() = None;
            }
        }
        // A failed or copy-only pass never opened its manifest here.
        // Its page handles cannot be protected by the next manifest.
        self.readers().clear();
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

    /// The page this pass already wrote with content `digest`, if any.
    pub(crate) fn remembered(&self, digest: [u8; 32]) -> Option<PageRef> {
        self.memo().as_ref()?.by_content.get(&digest).copied()
    }

    pub(crate) fn remember(&self, digest: [u8; 32], page: PageRef) {
        if let Some(memo) = self.memo().as_mut() {
            memo.by_content.insert(digest, page);
        }
    }

    pub(crate) fn decoded_rows(&self) -> u64 {
        self.shared.rows.load(Ordering::Relaxed)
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
    pin: Option<Arc<RootPin>>,
    types: PhantomData<fn() -> (K, V, S)>,
}

impl<K, V, S> Clone for PagedTreeStore<K, V, S> {
    fn clone(&self) -> Self {
        Self {
            pages: self.pages.clone(),
            decoded: self.decoded.clone(),
            pin: self.pin.clone(),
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
            pin: None,
            types: PhantomData,
        }
    }
}

impl<K, V, S> PagedTreeStore<K, V, S> {
    /// Queue only weak references: a seed or failed checkpoint may never
    /// open a manifest. No pending request can keep its home alive.
    pub(crate) fn when_pinned(&self, eviction: Eviction<K, V, S, Self>)
    where
        Self: NodeStore<K, V, S, Handle = PageRef>,
        K: Send + Sync + 'static,
        V: Send + Sync + 'static,
        S: Send + Sync + 'static,
    {
        if let Some(address) = eviction.subtree_address()
            && let Some(memo) = self.pages.memo().as_mut()
            && !memo.scheduled.insert(address)
        {
            return;
        }
        let decoded = Arc::downgrade(&self.decoded);
        self.pages.readers().push(Box::new(move |pages, pin| {
            if let Some(decoded) = decoded.upgrade() {
                eviction.install(
                    Self {
                        pages: pages.clone(),
                        decoded,
                        pin: Some(pin.clone()),
                        types: PhantomData,
                    },
                    pin,
                );
            }
        }));
    }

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

    fn shares_handles(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.pages.shared, &other.pages.shared)
    }

    fn load(&self, handle: &PageRef) -> Result<Arc<Node<K, V, S, PageRef>>, Error> {
        self.pages.loaded();
        if let Some(node) = self.decoded.get(*handle) {
            return Ok(node);
        }
        let (node, body) = node::load(&self.pages, *handle)?;
        if let worth_ptree::NodeBody::Leaf(entries) = node.body() {
            self.pages
                .shared
                .rows
                .fetch_add(worth_id::usize_to_u64(entries.len()), Ordering::Relaxed);
        }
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
