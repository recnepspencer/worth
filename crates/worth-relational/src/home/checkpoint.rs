//! Checkpoints. `PTree::flush` persists every tree node built since the
//! last checkpoint, bottom-up, and one manifest page records what the root
//! holds besides trees — its incarnation and branch references — with the
//! cold roots of its home rows and commit graph in its links. Each retained
//! commit's page links its write log and its snapshot's row and index
//! roots, so the store's reclamation sees exactly what a checkpoint
//! reaches. Opening reads the manifest page and nothing else; commits the
//! checkpoint covers are never replayed.

use std::collections::BTreeMap;
use std::sync::Arc;

use worth_id::{usize_to_u64, BranchId, CommitId, HomeId, HomeIncarnation, Stamp};
use worth_store::{PageRef, Store};
use worth_value::{
    decode_column, encode_column, ColumnReader, ColumnWriter, Error as ValueError, TypeFingerprint,
    WorthBinaryValue,
};

use super::{Home, Writer};
use crate::commit::{sharing_fields, sharing_of, DbRoot};
use crate::constraints::MembershipClosure;
use crate::derived::{put_heads, repointed, take_heads, DerivedHeads, HeadWire};
use crate::git::{BranchRef, CommitGraph, DurabilityPolicy};
use crate::lifecycle::{admit, CheckpointOp};
use crate::pages::{
    put_tree, read_body, take_tree, transplant, write_body, Incoming, Outgoing, Pages, TreeWire,
};
use crate::rows::RowSpace;
use crate::Error;

/// What a checkpoint's manifest page holds; the tree roots' pages are its
/// links, in field order.
struct Manifest {
    incarnation: u64,
    next_branch: u64,
    branches: Vec<BranchRef>,
    home_rows: TreeWire<(u64, Option<Stamp>)>,
    commit_ids: TreeWire<u64>,
    commits: TreeWire<u64>,
    /// Each branch head's settled derived parts, on pages after the trees'.
    derived: Vec<HeadWire>,
}

fn put_reference(out: &mut ColumnWriter, reference: &BranchRef) -> Result<(), ValueError> {
    let (sharing, bits) = sharing_fields(reference.sharing);
    out.write(&reference.id.get())?;
    out.write(&reference.incarnation.get())?;
    out.write(&reference.movement_generation)?;
    out.write(&reference.head.to_bytes())?;
    out.write(&(sharing, bits))?;
    out.write(&(reference.durability == DurabilityPolicy::PowerLossDurable))?;
    out.write(&reference.redo_tip.map(|tip| tip.to_bytes()))?;
    out.write(&(reference.undo_group, (reference.clock, reference.rewinds)))?;
    out.write(&(
        reference.gesture.map(BranchId::get),
        reference.gesture_of.map(BranchId::get),
    ))
}

fn get_reference(
    input: &mut ColumnReader<'_>,
    incarnation: HomeIncarnation,
) -> Result<BranchRef, Error> {
    let id = BranchId::new(input.read()?);
    let _written_under: u64 = input.read()?;
    let movement_generation = input.read()?;
    let head = CommitId::from_bytes(input.read()?);
    let (sharing, bits): (u8, u8) = input.read()?;
    let durable: bool = input.read()?;
    let redo_tip: Option<[u8; 32]> = input.read()?;
    let (undo_group, (clock, rewinds)): (u64, (u64, u64)) = input.read()?;
    let (gesture, gesture_of): (Option<u64>, Option<u64>) = input.read()?;
    Ok(BranchRef {
        id,
        incarnation,
        movement_generation,
        head,
        sharing: sharing_of(sharing, bits)?,
        durability: if durable {
            DurabilityPolicy::PowerLossDurable
        } else {
            DurabilityPolicy::MemoryOnly
        },
        redo_tip: redo_tip.map(CommitId::from_bytes),
        undo_group,
        clock,
        rewinds,
        gesture: gesture.map(BranchId::new),
        gesture_of: gesture_of.map(BranchId::new),
    })
}

fn corrupt(what: &'static str) -> ValueError {
    ValueError::OutOfRange { what }
}

impl WorthBinaryValue for Manifest {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::new("worth.relational.manifest", 3)
        .field("incarnation", u64::FINGERPRINT)
        .field("next_branch", u64::FINGERPRINT)
        .field("home_rows", TreeWire::<(u64, Option<Stamp>)>::FINGERPRINT)
        .field("commit_ids", TreeWire::<u64>::FINGERPRINT)
        .field("commits", TreeWire::<u64>::FINGERPRINT)
        .field("derived", Vec::<HeadWire>::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 8 + 8 + 8 + 3 + 4;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        out.write(&(self.incarnation, self.next_branch))?;
        out.write(&usize_to_u64(self.branches.len()))?;
        for reference in &self.branches {
            put_reference(out, reference)?;
        }
        out.write(&self.home_rows)?;
        out.write(&self.commit_ids)?;
        out.write(&self.commits)?;
        out.write(&self.derived)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        let (incarnation, next_branch) = input.read()?;
        let mut branches = Vec::new();
        for _ in 0..input.read::<u64>()? {
            branches.push(
                get_reference(input, HomeIncarnation::new(incarnation))
                    .map_err(|_| corrupt("branch reference"))?,
            );
        }
        Ok(Self {
            incarnation,
            next_branch,
            branches,
            home_rows: input.read()?,
            commit_ids: input.read()?,
            commits: input.read()?,
            derived: input.read()?,
        })
    }
}

/// Persists every resident node `root` reaches and answers its manifest
/// body and links. Some flushed trees are built for the pass and dropped
/// in it (each branch's derived parts); the content-keyed memo is what
/// keeps their reused addresses from aliasing.
fn flush(root: &DbRoot) -> Result<(Vec<u8>, Vec<PageRef>), Error> {
    root.pages.flushing(|| {
        let mut out = Outgoing::new(&root.pages);
        let manifest = Manifest {
            incarnation: root.incarnation.get(),
            next_branch: root.next_branch,
            branches: root.branches.values().copied().collect(),
            home_rows: put_tree(root.home_rows.tree(), &mut out)?,
            commit_ids: put_tree(&root.graph.by_id, &mut out)?,
            commits: put_tree(&root.graph.by_ordinal, &mut out)?,
            derived: put_heads(&root.derived, &mut out)?,
        };
        Ok((encode_column(&manifest)?.into_vec(), out.into_links()))
    })
}

/// The trees a manifest page records, opened on their cold roots, with a
/// pin that keeps the page and all it reaches alive while they are held.
struct Opened {
    manifest: Manifest,
    home_rows: RowSpace,
    graph: CommitGraph,
    derived: DerivedHeads,
    pin: Arc<worth_store::RootPin>,
}

fn open_manifest(store: &Store, pages: &Pages, top: PageRef) -> Result<Opened, Error> {
    let (body, links) = read_body(store.pages(), top)?;
    let mut manifest: Manifest = decode_column(&body)?;
    let mut incoming = Incoming::new(pages, links);
    let home_rows = RowSpace::from_tree(take_tree(manifest.home_rows.take(), &mut incoming)?);
    let graph = CommitGraph {
        by_id: take_tree(manifest.commit_ids.take(), &mut incoming)?,
        by_ordinal: take_tree(manifest.commits.take(), &mut incoming)?,
    };
    let derived = take_heads(std::mem::take(&mut manifest.derived), &mut incoming)?;
    incoming.finish()?;
    Ok(Opened {
        manifest,
        home_rows,
        graph,
        derived,
        pin: Arc::new(store.pages().pin_root(top)?),
    })
}

/// The root a store's checkpoint holds, or `None` when it has none.
pub(crate) fn load(
    store: &Store,
    pages: &Pages,
    home: HomeId,
    roots: &[PageRef],
) -> Result<Option<DbRoot>, Error> {
    let Some(top) = roots.first() else {
        return Ok(None);
    };
    let opened = open_manifest(store, pages, *top)?;
    Ok(Some(DbRoot {
        home,
        home_rows: opened.home_rows,
        membership: MembershipClosure::default(),
        branches: opened
            .manifest
            .branches
            .into_iter()
            .map(|reference| (reference.id, reference))
            .collect(),
        graph: opened.graph,
        incarnation: HomeIncarnation::new(opened.manifest.incarnation),
        next_branch: opened.manifest.next_branch,
        derived: opened.derived,
        pages: pages.clone(),
        pin: Some(opened.pin),
    }))
}

/// Seeds a fresh store on `media` with `root` as its checkpoint: `root` is
/// flushed into its own store and every page it reaches is copied across.
/// The caller holds the writer lock of `root`'s home, so no checkpoint
/// reclaims a page while it is copied.
pub(crate) fn seed(
    media: Arc<dyn worth_store::Media>,
    config: &super::HomeConfig,
    root: &DbRoot,
) -> Result<(), Error> {
    let (store, recovery) = Store::open_shared(media, config.store())?;
    if !recovery.records().is_empty() || !recovery.roots().is_empty() {
        return Err(Error::Schema("an environment fork needs empty media"));
    }
    let (body, links) = flush(root)?;
    let mut copied = BTreeMap::new();
    let links = links
        .into_iter()
        .map(|link| transplant(root.pages.store(), store.pages(), link, &mut copied))
        .collect::<Result<Vec<_>, Error>>()?;
    let top = write_body(store.pages(), &body, &links)?;
    store.checkpoint(&[top], store.last_lsn())?;
    Ok(())
}

impl Home {
    /// Persists the current root and publishes it as the store's checkpoint,
    /// retiring the WAL it covers; answers the LSN it covers.
    ///
    /// Holds the writer lock, so the checkpoint is exactly the records
    /// through its LSN. The root that replaces the current one holds only
    /// store handles: what was built in memory is persisted and released,
    /// and from then on the store's frame cache alone decides what stays
    /// resident.
    pub fn checkpoint(&self) -> Result<u64, Error> {
        admit::<CheckpointOp>(&self.shared.admission)?;
        self.checkpoint_locked(&mut *self.writer()?)
    }

    /// [`Home::checkpoint`] under a writer lock the caller already holds.
    pub(super) fn checkpoint_locked(&self, writer: &mut Writer) -> Result<u64, Error> {
        let store = &self.shared.store;
        let lsn = store.last_lsn();
        let (body, links) = flush(&writer.root)?;
        let top = write_body(store.pages(), &body, &links)?;
        store.checkpoint(&[top], lsn)?;
        let opened = open_manifest(store, &writer.root.pages, top)?;
        let rows_of = |head| Ok(opened.graph.get(head)?.snapshot.rows.clone());
        let derived = repointed(&writer.root.derived, rows_of, &opened.derived)?;
        let cold = Arc::new(DbRoot {
            home_rows: opened.home_rows,
            graph: opened.graph,
            derived,
            pin: Some(opened.pin),
            ..(*writer.root).clone()
        });
        writer.root = cold.clone();
        if let Ok(mut published) = self.shared.published.write()
            && published.1 <= lsn.get()
        {
            *published = (cold, lsn.get());
        }
        Ok(lsn.get())
    }

    /// Tree nodes this home has persisted to its store's pages since it
    /// opened. A checkpoint persists only the nodes it built since the
    /// last: whatever is still on the pages it last wrote is linked again.
    pub fn tree_persists(&self) -> Result<u64, Error> {
        Ok(self.root()?.pages.persists())
    }

    /// Tree nodes this home has loaded from its store's pages since it
    /// opened. A root a checkpoint left cold loads each node a read
    /// reaches; a resident root loads none.
    pub fn tree_loads(&self) -> Result<u64, Error> {
        Ok(self.root()?.pages.loads())
    }
}
