//! Checkpoints. `PTree::flush` persists new tree nodes bottom-up. The
//! manifest records the incarnation, branch references and authority clock
//! high-water mark and links the cold home rows and commit graph. Retained
//! commits link their write logs, rows and indexes for reclamation.
//! Opening reads only the manifest and skips replay of covered commits.

mod manifest;
mod reference;
use manifest::Manifest;
use std::collections::BTreeMap;
use std::sync::{Arc, MutexGuard};

use worth_id::{HomeId, HomeIncarnation};
use worth_store::{PageRef, RootPin, Store};
use worth_value::{decode_admitted, encode_column, DecodeBudget};

use super::declarations::Declarations;
use super::inventory::PublishedCut;
use super::{Home, Writer};
use crate::Error;
use worth_relational::{admit, CheckpointOp};
use worth_relational::{put_heads, take_heads, DerivedHeads};
use worth_relational::{
    put_tree, read_body, take_tree, transplant, write_body, Incoming, Outgoing, Pages,
};
use worth_relational::{resplice, DbRoot, LogPosition, Staged};
use worth_relational::{AuthorityLanes, MembershipClosure};
use worth_relational::{BranchRef, CommitGraph, RowSpace};

/// Persists every resident node `root` reaches and answers its manifest
/// body, recording `clock` as the authority clock's high-water mark, and
/// links. Some flushed trees are built for the pass and dropped
/// in it (each branch's derived parts); the pass's memo keys nodes by ids
/// never given out twice, so their reused addresses cannot alias.
pub(super) fn flush(
    root: &DbRoot,
    clock: i64,
    declarations: &Declarations,
    isolation: Option<[u8; 32]>,
) -> Result<(Vec<u8>, Vec<PageRef>), Error> {
    root.pages
        .flushing(|| encode_flush(root, clock, declarations, isolation))
}

/// Persists every resident node `root` reaches using a scoped, non-escapable
/// [`worth_store::ReplicaPageWriter`] and returns the manifest root page.
pub(super) fn flush_replica(
    root: &DbRoot,
    clock: i64,
    declarations: &Declarations,
    writer: worth_store::ReplicaPageWriter,
) -> Result<PageRef, Error> {
    root.pages.flushing_with(writer, || {
        let (body, links) = encode_flush(root, clock, declarations, None)?;
        root.pages.write_body(&body, &links)
    })
}

fn encode_flush(
    root: &DbRoot,
    clock: i64,
    declarations: &Declarations,
    isolation: Option<[u8; 32]>,
) -> Result<(Vec<u8>, Vec<PageRef>), Error> {
    let mut out = Outgoing::new(&root.pages);
    let heads = root.derived.checkpoint_heads();
    let manifest = Manifest {
        declarations: declarations.binding.clone(),
        relations: declarations.relations.to_vec(),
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
}

/// The trees a manifest page records, opened on their cold roots, with a
/// pin that keeps the page and all it reaches alive while they are held.
pub(super) struct Opened {
    manifest: Manifest,
    pub(super) home_rows: RowSpace,
    pub(super) graph: CommitGraph,
    pub(super) derived: DerivedHeads,
    pub(super) pin: Arc<RootPin>,
}

pub(super) fn open_manifest(
    pages: &Pages,
    top: PageRef,
    declarations: &Declarations,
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
    declarations.require(&manifest.declarations, &manifest.relations)?;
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
        limits: Default::default(),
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
    declarations: &Declarations,
    isolation: Option<[u8; 32]>,
) -> Result<Option<(DbRoot, i64)>, Error> {
    let Some(top) = roots.first() else {
        return Ok(None);
    };
    let opened = open_manifest(pages, *top, declarations, isolation)?;
    Ok(Some(opened.into_root(pages, home)))
}

impl Opened {
    pub(super) fn declaration_digest(&self) -> [u8; 32] {
        self.manifest.declarations.layout
    }

    pub(super) fn into_root(self, pages: &Pages, home: HomeId) -> (DbRoot, i64) {
        let clock = self.manifest.authority_clock;
        let root = DbRoot {
            home,
            workers: None,
            home_rows: self.home_rows,
            membership: MembershipClosure::default(),
            authority: AuthorityLanes::default(),
            branches: self
                .manifest
                .branches
                .into_iter()
                .map(|reference| (reference.id, reference))
                .collect(),
            graph: self.graph,
            incarnation: HomeIncarnation::new(self.manifest.incarnation),
            next_branch: self.manifest.next_branch,
            derived: self.derived.into(),
            pages: pages.clone(),
            _pin: Some(self.pin),
        };
        (root, clock)
    }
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
    declarations: &Declarations,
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

pub(super) enum CheckpointMode<'a> {
    Ordinary,
    Poll,
    Reclaim(&'a mut usize),
}

impl From<bool> for CheckpointMode<'_> {
    fn from(poll: bool) -> Self {
        if poll {
            Self::Poll
        } else {
            Self::Ordinary
        }
    }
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
        let one = self.checkpoint_guard()?;
        let lsn = self.checkpoint_locked(
            self.writer()?,
            false,
            None,
            |_| Ok(()),
            |cut, (), _, _| Ok(cut.lsn),
        )?;
        drop(one);
        self.log_covered();
        Ok(lsn)
    }

    /// Explicit maintenance pass: flushes the current root and runs full
    /// reachability reclamation over the page table, compacting the CoW
    /// index arena and truncating `pages/slots.dat`. Answers the number of
    /// retired page slots.
    pub fn reclaim_pages(&self) -> Result<usize, Error> {
        let pass = admit::<CheckpointOp>(&self.shared.admission)?;
        self.log_incarnation(&pass)?;
        let _one = self.checkpoint_guard()?;
        let mut retired = 0;
        self.checkpoint_locked(
            self.writer()?,
            CheckpointMode::Reclaim(&mut retired),
            None,
            |_| Ok(()),
            |_, (), _, _| Ok(()),
        )?;
        Ok(retired)
    }

    /// Capture the suffix during flush and trace, then resplice and finish under the writer.
    pub(super) fn checkpoint_locked<'m, T, R>(
        &self,
        mut writer: MutexGuard<'_, Writer>,
        mode: impl Into<CheckpointMode<'m>>,
        mut start: Option<worth_store::ArchiveStart<'_>>,
        trace: impl FnOnce(&DbRoot) -> Result<T, Error>,
        finish: impl FnOnce(PublishedCut, T, &DbRoot, &[(Arc<Staged>, LogPosition)]) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let mut mode = mode.into();
        let poll = matches!(mode, CheckpointMode::Poll);
        let reclaim = matches!(mode, CheckpointMode::Reclaim(_));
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
            .cold_root(&base, lsn, poll, start.as_mut(), reclaim)
            .map(|root| (root, trace(&base)));
        let mut writer = self.writer()?;
        // Roll back a failed reservation only between writer cuts.
        drop(start);
        let logged = writer.since_checkpoint.take().unwrap_or_default();
        let ((mut cold, cut, retired), traced) = cold?;
        if let CheckpointMode::Reclaim(slot) = &mut mode {
            **slot = retired;
        }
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
        reclaim: bool,
    ) -> Result<(DbRoot, PublishedCut, usize), Error> {
        let store = &self.shared.store;
        // The clock read now: no later reading is ever earlier, so the
        // mark recorded never runs ahead of what readers were shown.
        let (body, links) = flush(
            base,
            self.shared.clock.maintenance_floor(),
            &self.shared.declarations,
            None,
        )?;
        let top = write_body(store.pages(), &body, &links)?;
        let receipt = match start {
            Some(reserved) => reserved.publish_held(&[top])?,
            None if reclaim => store.reclaim_pages(&[top], lsn)?,
            None if poll => store.try_checkpoint(&[top], lsn)?,
            None => store.checkpoint(&[top], lsn)?,
        };
        let opened = open_manifest(&base.pages, top, &self.shared.declarations, None)?;
        self.shared.clock.cover(opened.manifest.authority_clock);
        let derived = opened.derived.into();
        let cold = DbRoot {
            home_rows: opened.home_rows,
            graph: CommitGraph {
                limits: base.graph.limits,
                ..opened.graph
            },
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
            receipt.retired_pages,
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
