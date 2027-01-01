//! Reads: one pinned, immutable snapshot of a branch as one principal may
//! observe it, the one door every typed read goes through.
//! Every read is decided by the governed disclosure (S8): a row the reader
//! may not see and a row that does not exist answer the same way.

mod access;
mod causal;
mod coverage;
mod fields;
mod graph;
mod group;
mod job;
// The answer evaluator borrows private read state. Keep its code with the
// memo store and its authority inside the read module.
#[path = "../memo/answers/mod.rs"]
mod answers;
mod pairs;
mod picks;
pub use picks::FollowLineage;
pub(crate) use picks::Picked;
pub use worth_query_settle::Followed;
mod preview;
mod settled;
pub(crate) use coverage::Gap;
pub(crate) use pairs::PairsOf;
pub(crate) use settled::Partition;
pub use settled::SettledPage;
mod changes;
mod shown;
pub(crate) use changes::changes_between;
pub use changes::{ChangeKind, EdgeChange, RowChange};
mod surface;
pub use shown::{ReviewedHead, Shown};

use std::marker::PhantomData;
use std::sync::Arc;

use worth_id::{BranchId, CommitId, EntityId};

pub(crate) use answers::{
    capture_gesture, install_families, installed, question_stats, register_part_folds,
};
pub(crate) use answers::{column_of, inspect_answer, Asking, MemoWriter};
pub use answers::{
    Answer, CacheDisposition, ChildrenOf, CursorAt, CursorEntity, Disclose, DisplayQuestion,
    Explained, FunctionRead, JobEnd, JobStanding, JobTicket, NeighborIds, OrderedChildren, Read,
    ReadRefusal, ReadStop, Reads, Standing, StandingAnswer,
};
pub(crate) use graph::NeighborBatch;
pub use graph::Walk;
pub(crate) use job::JobContext;
pub use preview::ReadSource;
pub use preview::WorldRead;

use worth_authz::PurposeId;
use worth_home::{CommitPreview, ReleaseFence};
use worth_relational::Reader;
use worth_store::BlobStore;

use crate::home::Pinned;
use crate::home::{Core, DisclosureFingerprint, Fenced};
use crate::Error;
use worth_query_decl::Timestamp;

/// One branch commit as one principal observes it. It never moves: commits
/// after it are invisible to it, and it keeps the commit's pages alive
/// until the last clone drops. Its rows are disclosed by the principal's
/// authority as it stands at each read, so a revocation reaches a
/// snapshot taken before it. `Send + Sync + Clone`, for parallel readers.
pub struct ReadHead<P> {
    pub(crate) inner: PinnedCore,
    program: PhantomData<fn(P) -> P>,
}

#[derive(Clone)]
pub struct PinnedCore {
    pinned: Arc<Pinned>,
}

impl<P> Clone for ReadHead<P> {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            program: PhantomData,
        }
    }
}

impl<P> ReadHead<P> {
    /// Read the same commit under the same disclosure and job fences.
    #[inline]
    pub fn program_part<M: worth_query_decl::lowering::WorthPart>(&self) -> ReadHead<M>
    where
        P: worth_query_decl::lowering::Contains<M>,
    {
        ReadHead::from_inner(self.inner.clone())
    }

    #[inline]
    pub(crate) fn from_inner(inner: PinnedCore) -> Self {
        Self {
            inner,
            program: PhantomData,
        }
    }
    /// Pins `branch`'s head as `principal` observes it.
    #[inline]
    pub(crate) fn head(
        core: &Arc<Core>,
        branch: BranchId,
        reader: impl Into<Reader>,
    ) -> Result<Self, Error> {
        crate::read::PinnedCore::head(core, branch, reader).map(Self::from_inner)
    }

    /// Pins `commit` of `branch`'s history.
    #[inline]
    pub(crate) fn at(
        core: &Arc<Core>,
        branch: BranchId,
        reader: impl Into<Reader>,
        commit: CommitId,
    ) -> Result<Self, Error> {
        crate::read::PinnedCore::at(core, branch, reader, commit).map(Self::from_inner)
    }

    #[inline]
    pub(crate) fn from_view(core: &Arc<Core>, disclosed: Fenced, reader: Reader) -> Self {
        Self::from_inner(crate::read::PinnedCore::from_view(core, disclosed, reader))
    }

    /// Pins the settled head of a previewed commit, never published, its
    /// blobs read through the preview's in-memory overlay. What it computes
    /// is kept for the landing once [`Self::release_preview`] releases it.
    #[inline]
    pub(crate) fn previewed(
        (core, blobs): (&Arc<Core>, BlobStore),
        disclosed: Fenced,
        reader: Reader,
        scope: worth_relational::AttemptScope,
    ) -> Self {
        Self::from_inner(crate::read::PinnedCore::previewed(
            (core, blobs),
            disclosed,
            reader,
            scope,
        ))
    }

    /// Lend a movement's settled head and release its observations together.
    #[inline]
    pub(crate) fn inspect_preview<R>(
        core: &Arc<Core>,
        preview: &CommitPreview,
        reader: Reader,
        inspect: impl FnOnce(&WorldRead<'_, P>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let view = core.preview_view(preview, reader)?;
        let snapshot = Self::previewed(
            (core, preview.blobs().clone()),
            view,
            reader,
            worth_relational::AttemptScope::MergePreview,
        );
        let answer = inspect(&WorldRead::lend(&snapshot));
        snapshot.release_preview(preview, None, answer)
    }

    /// Pins one published side of a revert, for a comparison to read.
    #[inline]
    pub(crate) fn side(core: &Arc<Core>, disclosed: Fenced, reader: Reader) -> Self {
        Self::from_inner(crate::read::PinnedCore::side(core, disclosed, reader))
    }

    /// What a read of this snapshot reads through: the one door of every
    /// read, refused inside a producer that was not handed the snapshot.
    #[inline]
    pub(crate) fn pinned(&self) -> Result<&Pinned, Error> {
        self.inner.pinned()
    }

    /// Release the settled observation and any other branches consulted by
    /// differences together, including when inspection returned a refusal.
    #[inline]
    pub(crate) fn release_preview<T>(
        &self,
        preview: &CommitPreview,
        deadline: Option<Timestamp>,
        answer: Result<T, Error>,
    ) -> Result<T, Error> {
        self.inner.release_preview::<T>(preview, deadline, answer)
    }

    #[inline]
    pub fn branch(&self) -> BranchId {
        self.inner.branch()
    }

    /// The commit this snapshot shows.
    #[inline]
    pub fn commit(&self) -> CommitId {
        self.inner.commit()
    }

    /// The principal this snapshot discloses to.
    #[inline]
    pub fn principal(&self) -> EntityId {
        self.inner.principal()
    }

    /// The purpose this snapshot was disclosed for, if any.
    #[inline]
    pub fn purpose(&self) -> Option<PurposeId> {
        self.inner.purpose()
    }

    pub(crate) fn has_unrestricted_read_disclosure_inner(&self) -> Result<bool, Error> {
        self.inner.has_unrestricted_read_disclosure()
    }

    pub(crate) fn disclosure_fingerprint_inner(&self) -> Result<DisclosureFingerprint, Error> {
        self.inner.disclosure_fingerprint()
    }

    /// Probe declared index `I` on this pinned snapshot (typed read-only).
    #[inline]
    pub fn probe<
        I: worth_query_decl::lowering::WorthIndex<On: worth_query_decl::lowering::WorthEntity>,
    >(
        &self,
        probe: impl Into<I::Probe>,
    ) -> Result<Vec<crate::DisclosedEntity<I::On>>, Error>
    where
        P: worth_query_decl::lowering::Declares<worth_query_decl::lowering::Index, I>,
    {
        let raw = I::lower_probe(probe.into())?;
        self.inner.probe::<I>(&raw)
    }
}

impl crate::read::PinnedCore {
    pub(crate) fn head(
        core: &Arc<Core>,
        branch: BranchId,
        reader: impl Into<Reader>,
    ) -> Result<Self, Error> {
        core.require_open()?;
        let reader = reader.into();
        let fenced = core.open_view(branch, reader, None)?;
        Ok(Self::from_view(core, fenced, reader))
    }

    pub(crate) fn at(
        core: &Arc<Core>,
        branch: BranchId,
        reader: impl Into<Reader>,
        commit: CommitId,
    ) -> Result<Self, Error> {
        core.require_open()?;
        let reader = reader.into();
        let fenced = core.open_view(branch, reader, Some(commit))?;
        Ok(Self::from_view(core, fenced, reader))
    }

    pub(crate) fn from_view(core: &Arc<Core>, disclosed: Fenced, reader: Reader) -> Self {
        Self {
            pinned: Arc::new(Pinned::new(core.clone(), disclosed, reader)),
        }
    }

    pub(crate) fn previewed(
        (core, blobs): (&Arc<Core>, BlobStore),
        disclosed: Fenced,
        reader: Reader,
        scope: worth_relational::AttemptScope,
    ) -> Self {
        Self {
            pinned: Arc::new(Pinned::previewed(
                (core.clone(), blobs),
                disclosed,
                reader,
                scope,
            )),
        }
    }

    pub(crate) fn side(core: &Arc<Core>, disclosed: Fenced, reader: Reader) -> Self {
        Self {
            pinned: Arc::new(Pinned::in_attempt(core.clone(), disclosed, reader)),
        }
    }

    pub(crate) fn pinned_arc(&self) -> Result<&Arc<Pinned>, Error> {
        self.pinned.check_read()?;
        Ok(&self.pinned)
    }

    pub(crate) fn pinned(&self) -> Result<&Pinned, Error> {
        self.pinned.check_read()?;
        Ok(&self.pinned)
    }

    pub(crate) fn release_preview<T>(
        &self,
        preview: &CommitPreview,
        deadline: Option<Timestamp>,
        answer: Result<T, Error>,
    ) -> Result<T, Error> {
        let views = self.pinned.answer_views()?;
        let seen: Vec<_> = views.iter().map(Arc::as_ref).collect();
        // A recalled memo carries no evidence of the rows behind it.
        let recalled = match self.pinned.has_recalled() {
            true => seen.as_slice(),
            false => &[],
        };
        let fence = ReleaseFence::Settled(preview, &seen, recalled);
        let core = &self.pinned.core;
        let released = core.release_after(fence, deadline, || Ok::<_, Error>(answer))?;
        self.pinned.release_kept()?;
        released
    }

    pub(crate) fn branch(&self) -> BranchId {
        self.pinned.branch()
    }

    pub(crate) fn commit(&self) -> CommitId {
        self.pinned.commit()
    }

    pub(crate) fn principal(&self) -> EntityId {
        self.pinned.reader.principal()
    }

    pub(crate) fn purpose(&self) -> Option<PurposeId> {
        self.pinned.reader.purpose()
    }

    pub(super) fn has_unrestricted_read_disclosure(&self) -> Result<bool, Error> {
        Self::unrestricted_read(&self.pinned()?.core, self.branch(), self.pinned()?.reader)
    }

    // Historical pins share today's Home grants. Open only the branch head
    // to avoid walking history, even when the reader's posture is unchanged:
    // a grant to somebody else can introduce an uncovered scope.
    pub(crate) fn unrestricted_read(
        core: &Core,
        branch: BranchId,
        reader: Reader,
    ) -> Result<bool, Error> {
        crate::home::again(|| {
            let Some(opened) = core.try_open_view(branch, reader, None)? else {
                return Ok(false);
            };
            let fence = worth_home::ReleaseFence::DisclosureScopes(&opened.view);
            core.release_after(fence, None, || {
                Ok(opened
                    .view
                    .has_unrestricted_read_disclosure(core.lowered.has_home_records())?)
            })
        })
    }

    pub(super) fn disclosure_fingerprint(&self) -> Result<DisclosureFingerprint, Error> {
        self.pinned()?.posture()
    }

    pub(crate) fn rows_projected(&self) -> u64 {
        self.pinned.rows_disclosed()
    }
}
