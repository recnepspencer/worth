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
mod history;
mod memo;
mod pairs;
mod preview;
mod settled;
pub use coverage::Gap;
pub(crate) use settled::Partition;
pub use settled::{Incomplete, SettledPage, SettledView};
mod surface;

use std::marker::PhantomData;
use std::sync::Arc;

use worth_exec::{Refusals, Work};
use worth_id::{BranchId, CommitId, EntityId};

pub use graph::{NeighborBatch, Walk, WalkRelation};
pub use group::GroupTotal;
pub use memo::{Confined, MemoWriter, PreparedOrdered, ProduceError, Reading};
pub use preview::PreviewSnapshot;
pub use surface::SnapshotRead;

use worth_authz::PurposeId;
use worth_home::{CommitPreview, ReleaseFence};
use worth_relational::Reader;
use worth_store::BlobStore;

use crate::disclose::Pinned;
use crate::home::{Core, DisclosureFingerprint, Fenced};
use crate::{Error, Timestamp};

/// One branch commit as one principal observes it. It never moves: commits
/// after it are invisible to it, and it keeps the commit's pages alive
/// until the last clone drops. Its rows are disclosed by the principal's
/// authority as it stands at each read, so a revocation reaches a
/// snapshot taken before it. `Send + Sync + Clone`, for parallel readers.
pub struct PinnedSnapshot<P> {
    pinned: Arc<Pinned>,
    /// What the job reading it refused, if one does. A demand worked out
    /// beside a refusal is answered but not kept.
    refusals: Option<Refusals>,
    program: PhantomData<fn() -> P>,
}

impl<P> Clone for PinnedSnapshot<P> {
    fn clone(&self) -> Self {
        Self {
            pinned: self.pinned.clone(),
            refusals: self.refusals.clone(),
            program: PhantomData,
        }
    }
}

impl<P> PinnedSnapshot<P> {
    /// Pins `branch`'s head as `principal` observes it.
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

    /// Pins `commit` of `branch`'s history.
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
            refusals: None,
            program: PhantomData,
        }
    }

    /// The same snapshot, read by the job running under `work`.
    pub(crate) fn read_under(&self, work: &Work) -> Self {
        Self {
            refusals: Some(work.refusals()),
            ..self.clone()
        }
    }

    /// Pins the settled head of a previewed commit, never published, its
    /// blobs read through the preview's in-memory overlay. What it computes
    /// is kept for the landing once [`Self::release_preview`] releases it.
    pub(crate) fn previewed(
        (core, blobs): (&Arc<Core>, BlobStore),
        disclosed: Fenced,
        reader: Reader,
    ) -> Self {
        Self {
            pinned: Arc::new(Pinned::previewed((core.clone(), blobs), disclosed, reader)),
            refusals: None,
            program: PhantomData,
        }
    }

    /// Lend a movement's settled head and release its observations together.
    pub(crate) fn inspect_preview<R>(
        core: &Arc<Core>,
        preview: &CommitPreview,
        reader: Reader,
        inspect: impl FnOnce(&PreviewSnapshot<'_, P>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let view = core.preview_view(preview, reader)?;
        let snapshot = Self::previewed((core, preview.blobs().clone()), view, reader);
        let answer = inspect(&PreviewSnapshot::lend(&snapshot));
        snapshot.release_preview(preview, None, answer)
    }

    /// Pins one published side of a revert, for a comparison to read.
    pub(crate) fn side(core: &Arc<Core>, disclosed: Fenced, reader: Reader) -> Self {
        Self {
            pinned: Arc::new(Pinned::in_attempt(core.clone(), disclosed, reader)),
            refusals: None,
            program: PhantomData,
        }
    }

    /// What a read of this snapshot reads through: the one door of every
    /// read, refused inside a producer that was not handed the snapshot.
    pub(crate) fn pinned(&self) -> Result<&Pinned, Error> {
        self.pinned.check_read()?;
        Ok(&self.pinned)
    }

    /// Release the settled observation and any other branches consulted by
    /// differences together, including when inspection returned a refusal.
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

    pub fn branch(&self) -> BranchId {
        self.pinned.branch()
    }

    /// The commit this snapshot shows.
    pub fn commit(&self) -> CommitId {
        self.pinned.commit()
    }

    /// The principal this snapshot discloses to.
    pub fn principal(&self) -> EntityId {
        self.pinned.reader.principal()
    }

    /// The purpose this snapshot was disclosed for, if any.
    pub fn purpose(&self) -> Option<PurposeId> {
        self.pinned.reader.purpose()
    }

    /// Whether current governance guarantees Read on every row of this
    /// branch and ReadSensitive on every sensitive field, without probing
    /// any domain data. Even a deny on an absent entity prevents certification.
    /// This neither authorizes secret reveal nor grants custom capabilities.
    /// As for other historical reads, a revocation reaches an existing pin.
    pub fn has_unrestricted_read_disclosure(&self) -> Result<bool, Error> {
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
        crate::disclose::again(|| {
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

    /// The principal's disclosure posture on this snapshot's branch now:
    /// what decides what it may see, never the data it reads. Unrelated
    /// commits leave it byte-identical; a grant, a revocation or a window
    /// opening or lapsing moves it at once. Under a policy that inherits
    /// or withholds through relation edges, the edges decide too, so it
    /// names the commit that last moved one on the branch: moving an edge
    /// rotates it, and an ordinary data commit does not.
    /// Two principals with the same authority share it only when they are
    /// the same principal on the same branch. Caches keyed by it (with
    /// what they read) never leak across audiences or across a revocation.
    pub fn disclosure_fingerprint(&self) -> Result<DisclosureFingerprint, Error> {
        self.pinned()?.posture()
    }

    /// How many rows reads through this snapshot disclosed to its
    /// principal so far: rows it may not see never count, so the count
    /// tells nothing about them.
    pub fn rows_projected(&self) -> u64 {
        self.pinned.rows_disclosed()
    }
}
