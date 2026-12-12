//! Checkpoints. `PTree::flush` persists every tree node built since the
//! last checkpoint, bottom-up, and one manifest page records what the root
//! holds besides trees — its incarnation, branch references and the
//! authority clock's high-water mark — with the
//! cold roots of its home rows and commit graph in its links. Each retained
//! commit's page links its write log and its snapshot's row and index
//! roots, so the store's reclamation sees exactly what a checkpoint
//! reaches. Opening reads the manifest page and nothing else; commits the
//! checkpoint covers are never replayed.

use std::collections::BTreeMap;
use std::sync::{Arc, MutexGuard};

use worth_id::{usize_to_u64, BranchId, CommitId, HomeId, HomeIncarnation, Stamp};
use worth_store::{PageRef, RootPin, Store};
use worth_value::{
    decode_admitted, encode_column, ColumnReader, ColumnWriter, DecodeBudget, Error as ValueError,
    TypeFingerprint, WorthBinaryValue,
};

use super::declarations::Declarations;
use super::{Home, Writer};
use crate::commit::{
    resplice, sharing_fields, sharing_of, DbRoot, DeclarationBinding, LogPosition, Staged,
};
use crate::constraints::{AuthorityLanes, MembershipClosure};
use crate::derived::{put_heads, repointed, take_heads, DerivedHeads, HeadWire};
use crate::git::{BranchRef, CommitGraph, DurabilityPolicy};
use crate::lifecycle::{admit, CheckpointOp};
use crate::pages::{
    put_tree, read_body, take_tree, transplant, write_body, Incoming, Outgoing, Pages, TreeWire,
};
use crate::rows::RowSpace;
use crate::schema::InvariantSetDigest;
use crate::Error;

/// What a checkpoint's manifest page holds; the tree roots' pages are its
/// links, in field order.
struct Manifest {
    declarations: DeclarationBinding,
    incarnation: u64,
    /// The latest authority-clock reading handed out before the checkpoint,
    /// in unix micros: a reopened home's clock never reads earlier.
    authority_clock: i64,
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
    ))?;
    out.write(&reference.reconciled.to_bytes())
}

fn get_reference(
    input: &mut ColumnReader<'_>,
    incarnation: HomeIncarnation,
) -> Result<BranchRef, Error> {
    let id = BranchId::new(input.read()?);
    let _written_under: u64 = input.read()?;
    let movement_generation = input.read()?;
    let head = CommitId::from_bytes(input.read()?);
    let (sharing, bits): (u8, u64) = input.read()?;
    let durable: bool = input.read()?;
    let redo_tip: Option<[u8; 32]> = input.read()?;
    let (undo_group, (clock, rewinds)): (u64, (u64, u64)) = input.read()?;
    let (gesture, gesture_of): (Option<u64>, Option<u64>) = input.read()?;
    let reconciled = InvariantSetDigest::from_bytes(input.read()?);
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
        reconciled,
    })
}

fn corrupt(what: &'static str) -> ValueError {
    ValueError::OutOfRange { what }
}

impl WorthBinaryValue for Manifest {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::new("worth.relational.manifest", 8)
        .field("declarations", DeclarationBinding::FINGERPRINT)
        .field("incarnation", u64::FINGERPRINT)
        .field("authority_clock", i64::FINGERPRINT)
        .field("next_branch", u64::FINGERPRINT)
        .field("home_rows", TreeWire::<(u64, Option<Stamp>)>::FINGERPRINT)
        .field("commit_ids", TreeWire::<u64>::FINGERPRINT)
        .field("commits", TreeWire::<u64>::FINGERPRINT)
        .field("derived", Vec::<HeadWire>::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = DeclarationBinding::MIN_WIRE_BYTES + 8 + 8 + 8 + 8 + 3 + 4;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        out.write(&self.declarations)?;
        out.write(&(self.incarnation, self.next_branch))?;
        out.write(&self.authority_clock)?;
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
        let declarations = input.read()?;
        let (incarnation, next_branch) = input.read()?;
        let authority_clock = input.read()?;
        let mut branches = Vec::new();
        for _ in 0..input.read::<u64>()? {
            branches.push(
                get_reference(input, HomeIncarnation::new(incarnation))
                    .map_err(|_| corrupt("branch reference"))?,
            );
        }
        Ok(Self {
            declarations,
            incarnation,
            authority_clock,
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
/// body, recording `clock` as the authority clock's high-water mark, and
/// links. Some flushed trees are built for the pass and dropped
/// in it (each branch's derived parts); the content-keyed memo is what
/// keeps their reused addresses from aliasing.
fn flush(
    root: &DbRoot,
    clock: i64,
    declarations: Declarations,
) -> Result<(Vec<u8>, Vec<PageRef>), Error> {
    root.pages.flushing(|| {
        let mut out = Outgoing::new(&root.pages);
        let manifest = Manifest {
            declarations: declarations.binding,
            incarnation: root.incarnation.get(),
            authority_clock: clock,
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
    pin: Arc<RootPin>,
}

fn open_manifest(pages: &Pages, top: PageRef, declarations: Declarations) -> Result<Opened, Error> {
    let (body, links) = read_body(pages, top)?;
    let mut manifest: Manifest = decode_admitted(&body, DecodeBudget::STORED)?;
    declarations.require(manifest.declarations)?;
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
        pin: Arc::new(pages.pin_root(top)?),
    })
}

/// The root a store's checkpoint holds with its authority clock's
/// high-water mark, or `None` when it has none.
pub(super) fn load(
    pages: &Pages,
    home: HomeId,
    roots: &[PageRef],
    declarations: Declarations,
) -> Result<Option<(DbRoot, i64)>, Error> {
    let Some(top) = roots.first() else {
        return Ok(None);
    };
    let opened = open_manifest(pages, *top, declarations)?;
    let clock = opened.manifest.authority_clock;
    let root = DbRoot {
        home,
        home_rows: opened.home_rows,
        membership: MembershipClosure::default(),
        authority: AuthorityLanes::default(),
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
        _pin: Some(opened.pin),
    };
    Ok(Some((root, clock)))
}

/// Seeds a fresh store on `media` with `root` as its checkpoint, its
/// authority clock at `clock` and its log resuming strictly above `floor`
/// (at or above every stamp and LSN `root` holds): `root` is flushed into
/// its own store and every page it reaches is copied across.
/// The caller keeps `root`'s home from checkpointing (see
/// [`Home::with_pages_kept`]), so no page is reclaimed while it is copied.
pub(super) fn seed(
    media: Arc<dyn worth_store::Media>,
    config: &super::HomeConfig,
    (root, clock): (&DbRoot, i64),
    floor: worth_id::Stamp,
    blobs: &worth_store::BlobStore,
    declarations: Declarations,
) -> Result<(), Error> {
    let (store, _) = Store::open_above(media, config.store(), floor)?;
    super::blob_gc::seed_blobs(root, blobs, store.blobs())?;
    let (body, links) = flush(root, clock, declarations)?;
    let mut copied = BTreeMap::new();
    let source = root.pages.writer()?;
    let links = links
        .into_iter()
        .map(|link| transplant(source, store.pages(), link, &mut copied))
        .collect::<Result<Vec<_>, Error>>()?;
    let top = write_body(store.pages(), &body, &links)?;
    store.checkpoint(&[top], store.last_lsn())?;
    Ok(())
}

impl Home {
    /// Persists the current root and publishes it as the store's checkpoint,
    /// retiring the WAL it covers; answers the LSN it covers.
    ///
    /// The home lane is held only to take the root and its LSN, and again
    /// to install the result: flushing, writing pages and the manifest,
    /// and the store's checkpoint all run while every branch keeps
    /// committing. What was committed meanwhile is spliced onto the cold
    /// root again, staged as it was, so the root that replaces the current
    /// one holds store handles for all the checkpoint covers, and from then
    /// on the store's frame cache alone decides what stays resident.
    pub fn checkpoint(&self) -> Result<u64, Error> {
        admit::<CheckpointOp>(&self.shared.admission)?;
        self.checkpoint_unlocked()
    }

    /// [`Home::checkpoint`] past the admission fence, for a close.
    pub(super) fn checkpoint_unlocked(&self) -> Result<u64, Error> {
        let _one = self.checkpoint_guard()?;
        self.checkpoint_locked(self.writer()?, |_| Ok(()), |(lsn, _), (), _, _| Ok(lsn))
    }

    /// Keep checkpoint pages and blobs stable while other writers continue.
    pub(super) fn checkpoint_guard(&self) -> Result<MutexGuard<'_, ()>, Error> {
        self.shared
            .checkpointing
            .lock()
            .map_err(|_| Error::Poisoned)
    }

    /// Capture the suffix throughout both the flush and the off-lane trace.
    /// Finish under the same writer hold that takes and resplices the log.
    pub(super) fn checkpoint_locked<T, R>(
        &self,
        mut writer: MutexGuard<'_, Writer>,
        trace: impl FnOnce(&DbRoot) -> Result<T, Error>,
        finish: impl FnOnce(
            (u64, Arc<RootPin>),
            T,
            &DbRoot,
            &[(Arc<Staged>, LogPosition)],
        ) -> Result<R, Error>,
    ) -> Result<R, Error> {
        writer.since_checkpoint = Some(Vec::new());
        let base = Arc::clone(&writer.root);
        let lsn = self.shared.store.last_lsn();
        drop(writer);
        let cold = self.cold_root(&base, lsn).map(|root| (root, trace(&base)));
        let mut writer = self.writer()?;
        let logged = writer.since_checkpoint.take().unwrap_or_default();
        let ((mut cold, pin), traced) = cold?;
        for (staged, at) in &logged {
            resplice(&mut cold, staged, *at)?;
        }
        writer.root = Arc::new(cold);
        if writer.shown.is_empty() {
            *self.shared.published.write().map_err(|_| Error::Poisoned)? = Arc::clone(&writer.root);
        }
        let result = finish((lsn.get(), pin), traced?, &writer.root, &logged);
        drop(writer);
        result
    }

    /// Persists `base`, the root through `lsn`, as the store's checkpoint
    /// and answers it reopened on its cold pages.
    fn cold_root(
        &self,
        base: &DbRoot,
        lsn: worth_store::Lsn,
    ) -> Result<(DbRoot, Arc<RootPin>), Error> {
        let store = &self.shared.store;
        // The clock read now: no later reading is ever earlier, so the
        // mark recorded never runs ahead of what readers were shown.
        let (body, links) = flush(base, self.now()?.unix_micros(), self.shared.declarations)?;
        let top = write_body(store.pages(), &body, &links)?;
        store.checkpoint(&[top], lsn)?;
        let opened = open_manifest(&base.pages, top, self.shared.declarations)?;
        let rows_of = |head| Ok(opened.graph.get(head)?.snapshot.rows.clone());
        let derived = repointed(&base.derived, rows_of, &opened.derived)?;
        let cold = DbRoot {
            home_rows: opened.home_rows,
            graph: opened.graph,
            derived,
            _pin: Some(opened.pin.clone()),
            ..base.clone()
        };
        Ok((cold, opened.pin))
    }

    /// Runs `copy` over the root readers see while no checkpoint runs: the
    /// copy flushes that root through the pages a checkpoint flushes too.
    pub(super) fn with_pages_kept<R>(
        &self,
        copy: impl FnOnce(&DbRoot) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let _one = self.checkpoint_guard()?;
        copy(&*self.root()?)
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
