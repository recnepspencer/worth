//! Checkpoints. `PTree::flush` persists new tree nodes bottom-up. The
//! manifest records the incarnation, branch references and authority clock
//! high-water mark and links the cold home rows and commit graph. Retained
//! commits link their write logs, rows and indexes for reclamation.
//! Opening reads only the manifest and skips replay of covered commits.

mod reference;
use reference::{get_reference, put_reference};
use std::collections::BTreeMap;
use std::sync::{Arc, MutexGuard};

use worth_id::{usize_to_u64, HomeId, HomeIncarnation, Stamp};
use worth_store::{PageRef, RootPin, Store};
use worth_value::{
    decode_admitted, encode_column, ColumnReader, ColumnWriter, DecodeBudget, Error as ValueError,
    TypeFingerprint, WorthBinaryValue,
};

use super::declarations::Declarations;
use super::inventory::PublishedCut;
use super::{Home, Writer};
use crate::Error;
use worth_relational::{admit, CheckpointOp};
use worth_relational::{put_heads, take_heads, DerivedHeads, HeadWire};
use worth_relational::{
    put_tree, read_body, take_tree, transplant, write_body, Incoming, Outgoing, Pages, TreeWire,
};
use worth_relational::{resplice, DbRoot, DeclarationBinding, LogPosition, Staged};
use worth_relational::{AuthorityLanes, MembershipClosure};
use worth_relational::{BranchRef, CommitGraph};
use worth_relational::{GrantWire, RowSpace};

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
    grants: Vec<GrantWire>,
    home_rows: TreeWire<(u64, Option<Stamp>)>,
    commit_ids: TreeWire<u64>,
    commits: TreeWire<u64>,
    /// Each branch head's settled derived parts, on pages after the trees'.
    derived: Vec<HeadWire>,
}

fn corrupt(what: &'static str) -> ValueError {
    ValueError::OutOfRange { what }
}

impl WorthBinaryValue for Manifest {
    // Bind the cold commit tree's index format at the admission boundary.
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.relational.manifest", 14)
            .__derived_field("commit_node", CommitGraph::PAGE_FORMAT)
            .__derived_field("grants", Vec::<GrantWire>::FINGERPRINT)
            .__derived_field("declarations", DeclarationBinding::FINGERPRINT)
            .__derived_field("incarnation", u64::FINGERPRINT)
            .__derived_field("authority_clock", i64::FINGERPRINT)
            .__derived_field("next_branch", u64::FINGERPRINT)
            .__derived_field("home_rows", TreeWire::<(u64, Option<Stamp>)>::FINGERPRINT)
            .__derived_field("commit_ids", TreeWire::<u64>::FINGERPRINT)
            .__derived_field("commits", TreeWire::<u64>::FINGERPRINT)
            .__derived_field("derived", Vec::<HeadWire>::FINGERPRINT);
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
        out.write(&self.grants)?;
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
            grants: input.read()?,
            commit_ids: input.read()?,
            commits: input.read()?,
            derived: input.read()?,
        })
    }
}

/// Persists every resident node `root` reaches and answers its manifest
/// body, recording `clock` as the authority clock's high-water mark, and
/// links. Some flushed trees are built for the pass and dropped
/// in it (each branch's derived parts); the pass's memo keys nodes by ids
/// never given out twice, so their reused addresses cannot alias.
fn flush(
    root: &DbRoot,
    clock: i64,
    declarations: Declarations,
    isolation: Option<[u8; 32]>,
) -> Result<(Vec<u8>, Vec<PageRef>), Error> {
    root.pages.flushing(|| {
        let mut out = Outgoing::new(&root.pages);
        let heads = root.derived.checkpoint_heads();
        let manifest = Manifest {
            declarations: declarations.binding,
            incarnation: root.incarnation.get(),
            authority_clock: clock,
            next_branch: root.next_branch,
            branches: root.branches.values().copied().collect(),
            home_rows: put_tree(root.home_rows.tree(), &mut out)?,
            grants: root.home_rows.put_grants(&mut out)?,
            commit_ids: put_tree(&root.graph.by_id, &mut out)?,
            commits: put_tree(&root.graph.by_ordinal, &mut out)?,
            derived: put_heads(&heads, declarations.footprints, &mut out)?,
        };
        // A child carries a distinct wire tag. Live checkpoints and archive
        // bases keep their existing manifest format.
        let body = match isolation {
            None => encode_column(&manifest)?.into_vec(),
            Some(binding) => encode_column(&(binding, manifest))?.into_vec(),
        };
        Ok((body, out.into_links()))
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

fn open_manifest(
    pages: &Pages,
    top: PageRef,
    declarations: Declarations,
    isolation: Option<[u8; 32]>,
) -> Result<Opened, Error> {
    let (body, links) = read_body(pages, top)?;
    let mut manifest: Manifest = match isolation {
        None => decode_admitted(&body, DecodeBudget::STORED)?,
        Some(expected) => {
            let (binding, manifest): ([u8; 32], Manifest) =
                decode_admitted(&body, DecodeBudget::STORED)?;
            if binding != expected {
                return Err(Error::Schema("isolated recovery release mismatch"));
            }
            manifest
        }
    };
    declarations.require(manifest.declarations)?;
    if !manifest
        .branches
        .windows(2)
        .all(|pair| matches!(pair, [left, right] if left.id < right.id))
    {
        return Err(Error::Corrupt("branch order"));
    }
    let mut incoming = Incoming::new(pages, links);
    let mut home_rows = RowSpace::from_tree(take_tree(manifest.home_rows.take(), &mut incoming)?);
    home_rows.take_grants(std::mem::take(&mut manifest.grants), &mut incoming)?;
    if manifest
        .branches
        .first()
        .is_none_or(|b| b.id != worth_relational::MAIN || b.is_live() != isolation.is_none())
        || home_rows
            .grant_branches()
            .ne(manifest.branches.iter().map(BranchRef::id))
        || manifest
            .branches
            .last()
            .is_some_and(|b| b.id().get() >= manifest.next_branch)
    {
        return Err(Error::Corrupt("branch catalog"));
    }
    let graph = CommitGraph {
        by_id: take_tree(manifest.commit_ids.take(), &mut incoming)?,
        by_ordinal: take_tree(manifest.commits.take(), &mut incoming)?,
    };
    let heads = std::mem::take(&mut manifest.derived);
    let derived = take_heads(heads, declarations.footprints, &mut incoming)?;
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
    isolation: Option<[u8; 32]>,
) -> Result<Option<(DbRoot, i64)>, Error> {
    let Some(top) = roots.first() else {
        return Ok(None);
    };
    let opened = open_manifest(pages, *top, declarations, isolation)?;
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
        derived: opened.derived.into(),
        pages: pages.clone(),
        _pin: Some(opened.pin),
    };
    Ok(Some((root, clock)))
}

/// Seeds a fresh store above the selected log floor. The root is flushed into
/// its own store and every page it reaches is copied across.
/// The caller keeps `root`'s home from checkpointing (see
/// [`Home::with_pages_kept`]), so no page is reclaimed while it is copied.
pub(super) fn seed(
    store: &Store,
    isolation: Option<[u8; 32]>,
    (root, clock): (&DbRoot, i64),
    blobs: &worth_store::BlobStore,
    declarations: Declarations,
) -> Result<PageRef, Error> {
    super::blob_gc::seed_blobs(root, blobs, store.blobs())?;
    let (body, links) = flush(root, clock, declarations, isolation)?;
    let mut copied = BTreeMap::new();
    let source = root.pages.writer()?;
    let links = links
        .into_iter()
        .map(|link| {
            transplant(source, link, &mut copied, |body, links| {
                Ok(store.pages().write(body, links)?)
            })
        })
        .collect::<Result<Vec<_>, Error>>()?;
    let top = write_body(store.pages(), &body, &links)?;
    store.checkpoint(&[top], store.last_lsn())?;
    Ok(top)
}

impl Home {
    /// Persists the current root and publishes it as the store's checkpoint,
    /// retiring the WAL it covers; answers the LSN it covers.
    ///
    /// Capture under the writer, flush off-lane, then resplice the suffix
    /// onto the cold root so the store cache owns checkpoint residency.
    pub fn checkpoint(&self) -> Result<u64, Error> {
        let pass = admit::<CheckpointOp>(&self.shared.admission)?;
        self.log_incarnation(&pass)?;
        self.checkpoint_unlocked()
    }

    /// [`Home::checkpoint`] past the admission fence, for a close.
    pub(super) fn checkpoint_unlocked(&self) -> Result<u64, Error> {
        let _one = self.checkpoint_guard()?;
        self.checkpoint_locked(
            self.writer()?,
            false,
            None,
            |_| Ok(()),
            |cut, (), _, _| Ok(cut.lsn),
        )
    }

    /// Capture the suffix during flush and trace, then resplice and finish under the writer.
    pub(super) fn checkpoint_locked<T, R>(
        &self,
        mut writer: MutexGuard<'_, Writer>,
        poll: bool,
        mut start: Option<worth_store::ArchiveStart<'_>>,
        trace: impl FnOnce(&DbRoot) -> Result<T, Error>,
        finish: impl FnOnce(PublishedCut, T, &DbRoot, &[(Arc<Staged>, LogPosition)]) -> Result<R, Error>,
    ) -> Result<R, Error> {
        if !writer.root.reference(worth_relational::MAIN)?.is_live() {
            return Err(Error::EffectPosture {
                branch: worth_relational::MAIN,
            });
        }
        let lsn = self.store().last_lsn();
        if poll {
            self.store().try_check_checkpoint(lsn)?;
        } else {
            self.store().check_checkpoint(lsn)?;
        }
        writer.since_checkpoint = Some(Vec::new());
        let base = Arc::clone(&writer.root);
        drop(writer);
        let cold = self
            .cold_root(&base, lsn, poll, start.as_mut())
            .map(|root| (root, trace(&base)));
        let mut writer = self.writer()?;
        // Roll back a failed reservation only between writer cuts.
        drop(start);
        let logged = writer.since_checkpoint.take().unwrap_or_default();
        let ((mut cold, cut), traced) = cold?;
        for (staged, at) in &logged {
            resplice(&mut cold, staged, *at)?;
        }
        writer.root = Arc::new(cold);
        if writer.shown.is_empty() {
            *self.shared.published.write().map_err(|_| Error::Poisoned)? = Arc::clone(&writer.root);
        }
        let result = finish(cut, traced?, &writer.root, &logged);
        drop(writer);
        result
    }

    /// Persists `base`, the root through `lsn`, as the store's checkpoint
    /// and answers it reopened on its cold pages.
    fn cold_root(
        &self,
        base: &DbRoot,
        lsn: worth_store::Lsn,
        poll: bool,
        start: Option<&mut worth_store::ArchiveStart<'_>>,
    ) -> Result<(DbRoot, PublishedCut), Error> {
        let store = &self.shared.store;
        // The clock read now: no later reading is ever earlier, so the
        // mark recorded never runs ahead of what readers were shown.
        let (body, links) = flush(
            base,
            self.shared.clock.maintenance_floor(),
            self.shared.declarations,
            None,
        )?;
        let top = write_body(store.pages(), &body, &links)?;
        let receipt = match start {
            Some(reserved) => reserved.publish_held(&[top])?,
            None if poll => store.try_checkpoint(&[top], lsn)?,
            None => store.checkpoint(&[top], lsn)?,
        };
        let opened = open_manifest(&base.pages, top, self.shared.declarations, None)?;
        let derived = opened.derived.into();
        let cold = DbRoot {
            home_rows: opened.home_rows,
            graph: opened.graph,
            derived,
            _pin: Some(opened.pin.clone()),
            ..base.clone()
        };
        Ok((
            cold,
            PublishedCut {
                lsn: lsn.get(),
                pin: opened.pin,
                generation: receipt.generation,
                authority_floor: opened.manifest.authority_clock,
            },
        ))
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
}
