//! What a pinned snapshot reads through: one commit's rows, disclosed by
//! the principal's authority as it stands now. A snapshot never moves to
//! a later commit, but a revocation reaches it at once: whenever the
//! principal's posture moved since the view was taken, the commit is
//! disclosed afresh, fenced by the current head's rights, before anything
//! is read. A commit that can no longer be fenced (rewound out of its
//! branch, or its branch deleted) refuses every read rather than answering
//! under authority that no longer stands.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, PoisonError, RwLock};

use worth_home::ReleaseFence;
use worth_id::{BranchId, CommitId, EntityId};
use worth_query_decl::FieldId;
use worth_relational::{AttemptScope, EdgeDiff, FieldMerge, ReadView, Reader, RowDiff};
use worth_store::BlobStore;

use crate::home::{Core, DisclosureFingerprint, Fenced};
use crate::memo::Answers;
use crate::{Error, Unknown};

mod group;
mod kept;

/// A pinned snapshot's state: the home, the reader, the commit it
/// shows and the view current for the posture it was disclosed under.
pub(crate) struct Pinned {
    pub(crate) core: Arc<Core>,
    pub(crate) reader: Reader,
    fence: Fence,
    /// Where the blobs the pinned rows refer to are read: the home's, or a
    /// previewed commit's in-memory overlay of them.
    blobs: BlobStore,
    // Immutable acquisition evidence, never replaced by a refenced view.
    origin: Arc<ReadView>,
    current: RwLock<Disclosed>,
    /// Rows disclosed by views this snapshot let go of.
    disclosed_before: AtomicU64,
    /// Whether an attempt's reading was answered by a durable memo, which
    /// carries no evidence of the rows behind it.
    recalled: AtomicBool,
    /// What a settled preview computed, until its release.
    kept: Option<RwLock<Answers>>,
    /// Sampled question work awaiting this preview's release fence.
    pub(crate) pending: std::sync::Mutex<Vec<crate::memo::Completion>>,
}

enum Fence {
    Head,
    Attempt(AttemptScope),
    // The snapshot owns refencing and counts every disclosed row. The
    // confined producer keeps separate evidence for its single answer.
    Confined(Arc<Pinned>),
}

/// The view a posture discloses the pinned commit through.
struct Disclosed {
    posture: DisclosureFingerprint,
    view: Arc<ReadView>,
    earlier: Vec<Arc<ReadView>>,
}

impl Pinned {
    /// Pins the view `fenced` holds, disclosed under its posture until
    /// the principal's posture at the head moves.
    pub(crate) fn new(core: Arc<Core>, fenced: Fenced, reader: Reader) -> Self {
        let Fenced { posture, view } = fenced;
        let blobs = core.rel.blobs().clone();
        Self::fenced_by((core, blobs), reader, Fence::Head, posture, Arc::new(view))
    }

    /// Pins a write attempt's view of the head it began on, disclosed
    /// under the authority the attempt began with for as long as it lives:
    /// the attempt's transaction, not the head, fences that authority.
    pub(crate) fn in_attempt(core: Arc<Core>, fenced: Fenced, reader: Reader) -> Self {
        let Fenced { posture, view } = fenced;
        let source = (core.clone(), core.rel.blobs().clone());
        Self::fenced_by(
            source,
            reader,
            Fence::Attempt(AttemptScope::Rehearsal),
            posture,
            Arc::new(view),
        )
    }

    /// Pins a previewed commit's settled head, never published, disclosed
    /// under the authority it was settled with, as an attempt's view is:
    /// its blobs read through the preview's in-memory overlay. What it
    /// computes is kept, but for a merge that would start a relation epoch
    /// as it lands: no later reading is keyed as these are.
    pub(crate) fn previewed(
        source: (Arc<Core>, BlobStore),
        Fenced { posture, view }: Fenced,
        reader: Reader,
        scope: AttemptScope,
    ) -> Self {
        Self {
            kept: view.epoch_certified().then(RwLock::default),
            ..Self::fenced_by(
                source,
                reader,
                Fence::Attempt(scope),
                posture,
                Arc::new(view),
            )
        }
    }

    fn fenced_by(
        (core, blobs): (Arc<Core>, BlobStore),
        reader: Reader,
        fence: Fence,
        posture: DisclosureFingerprint,
        view: Arc<ReadView>,
    ) -> Self {
        Self {
            core,
            reader,
            fence,
            blobs,
            origin: view.clone(),
            current: RwLock::new(Disclosed {
                posture,
                view,
                earlier: Vec::new(),
            }),
            disclosed_before: AtomicU64::new(0),
            recalled: AtomicBool::new(false),
            kept: None,
            pending: std::sync::Mutex::default(),
        }
    }

    pub(crate) fn scope(&self) -> AttemptScope {
        match &self.fence {
            Fence::Head => AttemptScope::Canonical,
            Fence::Attempt(scope) => *scope,
            Fence::Confined(source) => source.scope(),
        }
    }

    pub(crate) fn is_attempt(&self) -> bool {
        matches!(self.fence, Fence::Attempt(_))
    }

    pub(crate) fn for_producer(
        self: &Arc<Self>,
        posture: DisclosureFingerprint,
        view: &Arc<ReadView>,
    ) -> Self {
        let own = match self.records() {
            true => view.for_producer(self.core.config.engine.memo_policy().max_reading_units()),
            false => view.clone(),
        };
        // A preview is released once, for all its producers read: even what
        // a handled refusal observed stays with `ReleaseFence::Settled`.
        if self.is_attempt() && !Arc::ptr_eq(&own, view) {
            let mut current = self.current.write().unwrap_or_else(PoisonError::into_inner);
            current.earlier.push(own.clone());
        }
        Self::fenced_by(
            (self.core.clone(), self.blobs.clone()),
            self.reader,
            Fence::Confined(self.clone()),
            posture,
            own,
        )
    }

    /// Refuses a read of this snapshot from inside a producer's callback,
    /// unless it is the one the callback was handed.
    pub(crate) fn check_read(&self) -> Result<(), Error> {
        match self.fence {
            Fence::Confined(_) => Ok(()),
            Fence::Head | Fence::Attempt(_) => self.core.lowered.settlement.check(),
        }
    }

    /// Notes a reading answered by a durable memo: from here on, only this
    /// snapshot's exact posture may release what it read.
    pub(crate) fn note_recall(&self) {
        self.recalled.store(true, Ordering::Release);
    }

    pub(crate) fn has_recalled(&self) -> bool {
        self.recalled.load(Ordering::Acquire)
    }

    pub(crate) fn answer_views(&self) -> Result<Vec<Arc<ReadView>>, Error> {
        let current = self.current.read()?;
        let mut views = current.earlier.clone();
        views.push(current.view.clone());
        Ok(views)
    }

    /// Takes on `views` of an earlier commit, to be released with this
    /// preview's own.
    pub(crate) fn lend(&self, views: Vec<Arc<ReadView>>) -> Result<(), Error> {
        self.current.write()?.earlier.extend(views);
        Ok(())
    }

    /// The held view, read even through a poisoned lock: every critical
    /// section replaces the view whole, and every view this snapshot holds
    /// shows the same commit of the same branch.
    fn held(&self) -> Arc<ReadView> {
        let current = self.current.read().unwrap_or_else(PoisonError::into_inner);
        current.view.clone()
    }

    pub(crate) fn branch(&self) -> BranchId {
        self.held().branch()
    }

    /// The blobs the pinned rows refer to.
    pub(crate) fn blobs(&self) -> &BlobStore {
        &self.blobs
    }

    pub(crate) fn commit(&self) -> CommitId {
        self.held().commit()
    }

    /// The posture the pinned commit is disclosed under now: the
    /// principal's on the branch, which names the head's relation epoch
    /// when the policy reads relation edges, since the head's edges fence
    /// the pinned commit. A deleted branch leaves nothing to fence it by.
    pub(crate) fn posture(&self) -> Result<DisclosureFingerprint, Error> {
        if matches!(self.fence, Fence::Attempt(_)) {
            let current = self.current.read()?;
            return Ok(current.posture);
        }
        let posture = Unknown::Branch.absent(self.core.posture(self.reader, self.branch()))?;
        posture.ok_or(Error::SnapshotStale {
            commit: self.commit(),
        })
    }

    /// What `compute` answers through `view` of this snapshot, a refusal
    /// included, handed over only once the view may still be released
    /// ([`Core::release_after`]). A write attempt's transaction fences
    /// what it reads itself, so its answers are handed over as they are.
    pub(crate) fn release_after<T>(
        &self,
        view: &ReadView,
        compute: impl FnOnce() -> Result<T, Error>,
    ) -> Result<T, Error> {
        match &self.fence {
            Fence::Attempt(_) => compute(),
            Fence::Confined(source) => source.release_after(view, compute),
            Fence::Head => (self.core).release_after(ReleaseFence::Views(&[view]), None, compute),
        }
    }

    pub(crate) fn origin(&self) -> &ReadView {
        &self.origin
    }

    /// Recheck the disclosure of the originally offered view
    /// at the same clock sample that judges the bundle's earliest deadline.
    pub(crate) fn release_offer(
        &self,
        deadline: Option<worth_value::Timestamp>,
    ) -> Result<(), Error> {
        self.core
            .release_after(ReleaseFence::Views(&[&self.origin]), deadline, || Ok(()))
    }

    /// Whether what the snapshot disclosed through its held view may still
    /// be released, and the posture it was disclosed under still stands
    /// once it is: `false` once a window it relied on closed or the
    /// posture moved, a move landing during the release included.
    pub(crate) fn holds(&self, posture: DisclosureFingerprint) -> Result<bool, Error> {
        let view = self.held();
        match self.release_after(&view, || Ok(())) {
            Ok(()) => Ok(self.posture()? == posture),
            Err(Error::ReleaseUnavailable) => Ok(false),
            Err(failed) => Err(failed),
        }
    }

    /// Keep a repeatable answer (including a refusal) private until handoff.
    /// A write attempt has its own transaction fence and must never refresh.
    pub(crate) fn read<T>(
        &self,
        mut read: impl FnMut(&ReadView) -> Result<T, Error>,
    ) -> Result<T, Error> {
        again(|| {
            let view = self.view()?;
            self.release_after(&view, || read(&view))
        })
    }

    /// The view every read is answered through: the pinned commit under
    /// the principal's authority now.
    pub(crate) fn view(&self) -> Result<Arc<ReadView>, Error> {
        Ok(self.answer()?.1)
    }

    pub(crate) fn answer(&self) -> Result<(DisclosureFingerprint, Arc<ReadView>), Error> {
        match &self.fence {
            Fence::Attempt(_) => self.disclosed(),
            Fence::Head => {
                let (posture, view) = self.disclosed()?;
                Ok((posture, view.for_answer()))
            }
            Fence::Confined(source) => {
                let (posture, view) = source.disclosed()?;
                let current = self.current.read()?;
                if current.posture == posture {
                    return Ok((posture, current.view.clone()));
                }
                drop(current);
                let mut current = self.current.write()?;
                if current.posture != posture {
                    let retired = std::mem::replace(&mut current.view, view.for_answer());
                    current.earlier.push(retired);
                    current.posture = posture;
                }
                Ok((current.posture, current.view.clone()))
            }
        }
    }

    /// The view every read is answered through, with the posture it was
    /// disclosed under: one taken afresh, fenced by the head's rights now,
    /// whenever the principal's posture, or the head a settled row's
    /// witnesses are judged at, moved since the held one.
    pub(crate) fn disclosed(&self) -> Result<(DisclosureFingerprint, Arc<ReadView>), Error> {
        let posture = self.posture()?;
        let current = self.current.read()?;
        if current.posture == posture
            && (self.is_attempt() || self.core.rel.fences(&current.view)?)
        {
            return Ok((posture, current.view.clone()));
        }
        drop(current);
        // A peer may have refreshed the view between guards. Check the
        // actual view again before replacing it or relying on its fence.
        let mut current = self.current.write()?;
        let fenced = self.is_attempt() || self.core.rel.fences(&current.view)?;
        if current.posture != posture || !fenced {
            let Fenced { posture, mut view } = self.refenced(&current.view)?;
            view.inherit_deadlines(&current.view);
            let retired = std::mem::replace(&mut current.view, Arc::new(view));
            self.disclosed_before
                .fetch_add(retired.rows_disclosed(), Ordering::Relaxed);
            current.posture = posture;
        }
        Ok((current.posture, current.view.clone()))
    }

    /// The pinned commit disclosed afresh, fenced by the head's rights now:
    /// refused once the reader may no longer enter the branch.
    fn refenced(&self, held: &ReadView) -> Result<Fenced, Error> {
        let commit = held.commit();
        let opened = (self.core).open_view(held.branch(), self.reader, Some(commit));
        Unknown::Commit
            .absent(opened)?
            .ok_or(Error::SnapshotStale { commit })
    }

    /// How many rows reads through this snapshot disclosed to its reader:
    /// never a hidden row or index candidate, so it is the same however
    /// many rows the reader may not see. The count is read even through a
    /// poisoned lock: every critical section replaces the view whole, so
    /// the one it holds is consistent.
    pub(crate) fn rows_disclosed(&self) -> u64 {
        self.disclosed_before.load(Ordering::Relaxed) + self.held().rows_disclosed()
    }
}

impl Pinned {
    /// Resolve any side-specific attribution before releasing either view.
    pub(crate) fn snapshot_diff<T>(
        &self,
        earlier: &Self,
        project: impl Fn(&ReadView, &ReadView, Vec<RowDiff>) -> Result<T, worth_relational::Error>,
    ) -> Result<T, Error> {
        self.compare(earlier, |to, from| project(from, to, to.diff_from(from)?))
    }

    pub(crate) fn snapshot_edge_diff(&self, earlier: &Self) -> Result<Vec<EdgeDiff>, Error> {
        self.compare(earlier, |to, from| to.edge_diff_from(from))
    }

    fn compare<T>(
        &self,
        earlier: &Self,
        diff: impl Fn(&ReadView, &ReadView) -> Result<T, worth_relational::Error>,
    ) -> Result<T, Error> {
        if !Arc::ptr_eq(&self.core, &earlier.core) || self.reader != earlier.reader {
            return Err(Error::ForeignView);
        }
        if self.is_attempt() {
            let (from, to) = (earlier.view()?, self.view()?);
            // Landing fences the target's history by the new head. Share
            // that head's evidence through the end of inspection as well.
            if from.branch() == to.branch() {
                return Ok(diff(&to, &to.revision(from.commit())?)?);
            }
            self.current.write()?.earlier.push(from.clone());
            return Ok(diff(&to, &from)?);
        }
        again(|| {
            let (from, to) = (earlier.view()?, self.view()?);
            let fence = ReleaseFence::Views(&[&from, &to]);
            self.core
                .release_after(fence, None, || Ok(diff(&to, &from)?))
        })
    }

    pub(crate) fn field_merge(
        &self,
        entity: EntityId,
        field: FieldId,
    ) -> Result<Option<FieldMerge>, Error> {
        let aspect = self
            .core
            .lowered
            .layout(entity.table())?
            .aspect_of(field.index())?;
        // The source branch's grants may move independently of this pin's
        // target posture. Refresh the root before disclosing its identity.
        if matches!(self.fence, Fence::Attempt(_)) {
            return Ok(self.held().why_merged(entity, aspect)?);
        }
        again(|| {
            let view = self.refenced(&self.held())?.view;
            // The answer names the other branch it depends on; a refusal
            // is released through the pinned branch alone.
            let answer = view.why_merged(entity, aspect);
            let source = (answer.as_ref().ok().and_then(Option::as_ref))
                .and_then(|field| field.source_branch)
                .unwrap_or(view.branch());
            let fence = ReleaseFence::Across(&view, source);
            self.core.release_after(fence, None, || Ok(answer?))
        })
    }
}

/// Answers `attempt`, and once more when what it answered could not be
/// released because the reader's posture moved under it: the retry reads
/// under the posture that stands now. Never more than twice.
pub(crate) fn again<T>(mut attempt: impl FnMut() -> Result<T, Error>) -> Result<T, Error> {
    match attempt() {
        Err(Error::ReleaseUnavailable) => attempt(),
        answer => answer,
    }
}
