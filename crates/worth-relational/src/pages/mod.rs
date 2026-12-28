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
mod codec;
mod inspect;
mod node;
mod security;
mod spill;

use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use worth_ptree::{Node, NodeId};
use worth_store::{
    BlobId, BlobStore, DecodedCache, PageRef, PagedNodeStore, RecoveryReader, ReplicaPageWriter,
    RootPin, Store,
};
use worth_value::BlobRef;

use crate::Error;

pub use body::{read_body, transplant, write_body};
pub use codec::{put_tree, take_tree, TreeWire};
pub use codec::{Incoming, Outgoing, PageCodec};
pub(crate) use spill::Spilled;

/// What persisting a node answers: the page it is on.
pub(crate) type Persisted = Result<PageRef, Error>;

/// The paged trees of one home share this: the store's pages, load and
/// persist counters, and the flush memo of the checkpoint in progress.
#[derive(Clone)]
pub struct Pages {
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
}

/// What one checkpoint pass already persisted, so what many commits share
/// is walked, encoded and written once. The pass drops trees it built, so
/// an address it saw may name a later node: neither key is an address.
#[derive(Default)]
struct Memo {
    /// Each node walked, by an id never given out twice, and whether that
    /// walk offered evictions.
    by_node: BTreeMap<NodeId, (PageRef, bool)>,
    /// Each page by its body and links, so equal nodes built apart share it.
    by_content: BTreeMap<[u8; 32], PageRef>,
    /// Scoped, non-escapable replica checkpoint writer; dropped on pass exit.
    replica_writer: Option<ReplicaPageWriter>,
}

impl Pages {
    pub(crate) fn new(store: PagedNodeStore) -> Self {
        Self::build(Backing::Standalone(store))
    }

    pub fn recovering(reader: RecoveryReader) -> Self {
        Self::build(Backing::Home {
            reader,
            writers: OnceLock::new(),
        })
    }

    fn build(backing: Backing) -> Self {
        Self {
            audit: None,
            shared: Arc::new(PagesShared {
                backing,
                loads: AtomicU64::new(0),
                rows: AtomicU64::new(0),
                persists: AtomicU64::new(0),
                memo: Mutex::new(None),
                readers: Mutex::default(),
            }),
        }
    }

    pub fn activate(&self, store: &Store) -> Result<(), Error> {
        let Backing::Home { writers, .. } = &self.shared.backing else {
            return Err(Error::Schema("standalone tree has no home"));
        };
        writers
            .set((store.pages().clone(), store.blobs().clone()))
            .map_err(|_| Error::Schema("home pages already active"))
    }

    pub fn writer(&self) -> Result<&PagedNodeStore, Error> {
        match &self.shared.backing {
            Backing::Standalone(store) => Ok(store),
            Backing::Home { writers, .. } => writers
                .get()
                .map(|(store, _)| store)
                .ok_or(Error::Schema("cannot persist during recovery")),
        }
    }

    pub(super) fn write_page(&self, bytes: &[u8], links: &[PageRef]) -> Result<PageRef, Error> {
        if let Some(memo) = self.memo().as_ref()
            && let Some(writer) = &memo.replica_writer
        {
            return Ok(writer.write(bytes, links)?);
        }
        Ok(self.writer()?.write(bytes, links)?)
    }

    /// Writes a framed body + link tree using the active page writer (or the
    /// scoped [`ReplicaPageWriter`] during [`Self::flushing_with`]).
    pub fn write_body(&self, body: &[u8], links: &[PageRef]) -> Result<PageRef, Error> {
        body::write_body_on(self, body, links)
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
    pub fn pin_root(&self, page: PageRef) -> Result<RootPin, Error> {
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
    pub fn loads(&self) -> u64 {
        self.shared.loads.load(Ordering::Relaxed)
    }

    /// Whether a spilled field can be read through these pages.
    pub(crate) fn reads_blobs(&self) -> bool {
        match &self.shared.backing {
            Backing::Standalone(_) => self.audit.as_ref().is_some_and(|a| a.blobs.is_some()),
            Backing::Home { .. } => true,
        }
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

    /// A cache for nodes decoded from these pages, inside the store's own
    /// memory budget.
    fn decoded_cache<T: Send + Sync + 'static>(&self) -> DecodedCache<T> {
        match &self.shared.backing {
            Backing::Standalone(store) => store.decoded_cache(),
            Backing::Home { reader, .. } => reader.decoded_cache(),
        }
    }

    /// Nodes persisted (memo hits excluded) so far.
    pub fn persists(&self) -> u64 {
        self.shared.persists.load(Ordering::Relaxed)
    }

    /// Runs one checkpoint's flushes with a memo, so what many commits
    /// share is persisted once. The memo is cleared however the pass ends,
    /// a panic included, so no later pass answers with its pages.
    pub fn flushing<R>(&self, pass: impl FnOnce() -> Result<R, Error>) -> Result<R, Error> {
        self.flushing_inner(None, pass)
    }

    /// Runs one replica checkpoint flush using a scoped, non-escapable
    /// [`ReplicaPageWriter`] dropped automatically before this call returns.
    pub fn flushing_with<R>(
        &self,
        writer: ReplicaPageWriter,
        pass: impl FnOnce() -> Result<R, Error>,
    ) -> Result<R, Error> {
        self.flushing_inner(Some(writer), pass)
    }

    fn flushing_inner<R>(
        &self,
        replica_writer: Option<ReplicaPageWriter>,
        pass: impl FnOnce() -> Result<R, Error>,
    ) -> Result<R, Error> {
        struct Cleared<'a>(&'a Pages, bool);
        impl Drop for Cleared<'_> {
            fn drop(&mut self) {
                *self.0.memo() = None;
                if !self.1 {
                    self.0.readers().clear();
                }
            }
        }
        // A failed or copy-only pass never opened its manifest here.
        // Its page handles cannot be protected by the next manifest.
        self.readers().clear();
        let publishing = replica_writer.is_none();
        *self.memo() = Some(Memo {
            replica_writer,
            ..Memo::default()
        });
        let mut cleared = Cleared(self, false);
        let result = pass();
        cleared.1 = result.is_ok() && publishing;
        result
    }

    fn memo(&self) -> MutexGuard<'_, Option<Memo>> {
        self.shared
            .memo
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The page this pass persisted node `id` on, running `walk` unless an
    /// earlier walk made every offer this one would.
    fn once(&self, id: NodeId, evict: bool, walk: impl FnOnce() -> Persisted) -> Persisted {
        let walked = self
            .memo()
            .as_ref()
            .and_then(|memo| memo.by_node.get(&id).copied());
        if let Some((page, _)) = walked.filter(|&(_, offered)| offered || !evict) {
            return Ok(page);
        }
        let page = walk()?;
        if let Some(memo) = self.memo().as_mut() {
            memo.by_node.insert(id, (page, evict));
        }
        Ok(page)
    }

    /// The page this pass already wrote with content `digest`, if any.
    fn remembered(&self, digest: [u8; 32]) -> Option<PageRef> {
        self.memo().as_ref()?.by_content.get(&digest).copied()
    }

    fn remember(&self, digest: [u8; 32], page: PageRef) {
        if let Some(memo) = self.memo().as_mut() {
            memo.by_content.insert(digest, page);
        }
    }

    pub fn decoded_rows(&self) -> u64 {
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
/// shares. Decoded nodes and page frames share one budget and one eviction
/// policy, both the store's: `worth_store::SharedCachePool`. A
/// page that fails its checksum, names a reused slot or does not
/// decode refuses the read with [`Error::Store`] or [`Error::Corrupt`];
/// it never reads as an absent row.
pub struct PagedTreeStore<K, V, S> {
    pages: Pages,
    decoded: Arc<DecodedCache<Node<K, V, S, PageRef>>>,
    pin: Option<Arc<RootPin>>,
    types: PhantomData<fn() -> (K, V, S)>,
}
