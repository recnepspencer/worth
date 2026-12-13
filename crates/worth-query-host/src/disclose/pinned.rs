//! What a pinned snapshot reads through: one commit's rows, disclosed by
//! the principal's authority as it stands now. A snapshot never moves to
//! a later commit, but a revocation reaches it at once: whenever the
//! principal's posture moved since the view was taken, the commit is
//! disclosed afresh, fenced by the current head's rights, before anything
//! is read. A commit that can no longer be fenced (rewound out of its
//! branch, or its branch deleted) refuses every read rather than answering
//! under authority that no longer stands.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use worth_id::{BranchId, CommitId, EntityId};
use worth_query_decl::{FieldId, FieldType};
use worth_relational::{DisclosedCommit, FieldMerge, MergeDecision, ReadView, Reader, RowDiff};
use worth_value::Value;

use crate::home::{Core, DisclosureFingerprint, Fenced};
use crate::{Error, PrincipalId, Timestamp, TransactionKind, Unknown};

/// One disclosed first-parent change, newest first in a history.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FieldRevision<T> {
    pub commit: CommitId,
    pub kind: TransactionKind,
    /// The disclosed value after the write, absent for a clear.
    pub after: Option<T>,
    pub at: Timestamp,
    pub summary: String,
    pub actor: Option<PrincipalId>,
    pub replayed_from: Option<CommitId>,
    pub merge_decision: Option<MergeDecision>,
}

impl<T> FieldRevision<T> {
    fn from_account(
        account: DisclosedCommit,
        after: Option<T>,
        merge_decision: Option<MergeDecision>,
    ) -> Self {
        let actor = account.actor.value().and_then(|value| {
            if let Value::Entity(id) = value {
                Some(*id)
            } else {
                None
            }
        });
        Self {
            commit: account.commit,
            kind: account.kind.into(),
            after,
            at: account.at,
            summary: account.summary,
            actor,
            replayed_from: account.replayed_from,
            merge_decision,
        }
    }
}

/// A pinned snapshot's state: the home, the reader, the commit it
/// shows and the view current for the posture it was disclosed under.
pub(crate) struct Pinned {
    pub(crate) core: Arc<Core>,
    pub(crate) reader: Reader,
    fence: Fence,
    // Immutable acquisition evidence, never replaced by a refenced view.
    origin: Arc<ReadView>,
    current: Mutex<Disclosed>,
    /// Rows disclosed by views this snapshot let go of.
    disclosed_before: AtomicU64,
}

enum Fence {
    Head,
    Attempt,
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
        Self::fenced_by(core, reader, Fence::Head, posture, Arc::new(view))
    }

    /// Pins a write attempt's view of the head it began on, disclosed
    /// under the authority the attempt began with for as long as it lives:
    /// the attempt's transaction, not the head, fences that authority.
    pub(crate) fn in_attempt(core: Arc<Core>, fenced: Fenced, reader: Reader) -> Self {
        let Fenced { posture, view } = fenced;
        Self::fenced_by(core, reader, Fence::Attempt, posture, Arc::new(view))
    }

    fn fenced_by(
        core: Arc<Core>,
        reader: Reader,
        fence: Fence,
        posture: DisclosureFingerprint,
        view: Arc<ReadView>,
    ) -> Self {
        Self {
            core,
            reader,
            fence,
            origin: view.clone(),
            current: Mutex::new(Disclosed {
                posture,
                view,
                earlier: Vec::new(),
            }),
            disclosed_before: AtomicU64::new(0),
        }
    }

    pub(crate) fn for_producer(
        self: &Arc<Self>,
        posture: DisclosureFingerprint,
        view: &Arc<ReadView>,
    ) -> Self {
        Self::fenced_by(
            self.core.clone(),
            self.reader,
            Fence::Confined(self.clone()),
            posture,
            view.for_answer(),
        )
    }

    pub(crate) fn producer_views(&self) -> Result<Vec<Arc<ReadView>>, Error> {
        let current = self.current.lock()?;
        let mut views = current.earlier.clone();
        views.push(current.view.clone());
        Ok(views)
    }

    /// Fence the entire observation, including errors, against a fresh head.
    /// The selected root is retained directly, without a history walk.
    pub(crate) fn group_total(
        &self,
        slot: usize,
        owner: EntityId,
        bucket: i64,
        index: &'static str,
    ) -> Result<(u64, i128), Error> {
        let stale = || Error::SnapshotStale {
            commit: self.origin.commit(),
        };
        if matches!(self.fence, Fence::Attempt) {
            return Err(stale());
        }
        let open = || {
            self.core
                .try_open_view(self.origin.branch(), self.reader, None)?
                .ok_or_else(stale)
        };
        for _ in 0..2 {
            let head = open()?;
            let result = head.view.group_total(&self.origin, slot, owner, bucket);
            if self.core.rel.can_release_head(&head.view)? {
                if matches!(result, Err(worth_relational::Error::AggregateOverflow)) {
                    return Err(Error::AggregateOverflow { index });
                }
                return result.map_err(Error::from);
            }
        }
        Err(Error::ReleaseUnavailable)
    }

    /// The held view, read even through a poisoned lock: every critical
    /// section replaces the view whole, and every view this snapshot holds
    /// shows the same commit of the same branch.
    fn held(&self) -> Arc<ReadView> {
        let current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        current.view.clone()
    }

    pub(crate) fn branch(&self) -> BranchId {
        self.held().branch()
    }

    pub(crate) fn commit(&self) -> CommitId {
        self.held().commit()
    }

    /// The posture the pinned commit is disclosed under now: the
    /// principal's on the branch, which names the head's relation epoch
    /// when the policy reads relation edges, since the head's edges fence
    /// the pinned commit. A deleted branch leaves nothing to fence it by.
    pub(crate) fn posture(&self) -> Result<DisclosureFingerprint, Error> {
        if matches!(self.fence, Fence::Attempt) {
            let current = self.current.lock()?;
            return Ok(current.posture);
        }
        let posture = Unknown::Branch.absent(self.core.posture(self.reader, self.branch()))?;
        posture.ok_or(Error::SnapshotStale {
            commit: self.commit(),
        })
    }

    pub(crate) fn releases(&self, view: &ReadView) -> Result<bool, Error> {
        Ok(matches!(self.fence, Fence::Attempt) || self.core.rel.can_release(&[view], None)?)
    }

    /// Keep a repeatable answer (including a refusal) private until handoff.
    /// A write attempt has its own transaction fence and must never refresh.
    pub(crate) fn read<T>(
        &self,
        mut read: impl FnMut(&ReadView) -> Result<T, Error>,
    ) -> Result<T, Error> {
        for _ in 0..2 {
            let view = self.view()?;
            let answer = read(&view);
            if self.releases(&view)? {
                return answer;
            }
        }
        Err(Error::ReleaseUnavailable)
    }

    /// The view every read is answered through: the pinned commit under
    /// the principal's authority now.
    pub(crate) fn view(&self) -> Result<Arc<ReadView>, Error> {
        Ok(self.answer()?.1)
    }

    pub(crate) fn answer(&self) -> Result<(DisclosureFingerprint, Arc<ReadView>), Error> {
        match &self.fence {
            Fence::Attempt => self.disclosed(),
            Fence::Head => {
                let (posture, view) = self.disclosed()?;
                Ok((posture, view.for_answer()))
            }
            Fence::Confined(source) => {
                let (posture, view) = source.disclosed()?;
                let mut current = self.current.lock()?;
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
    /// whenever the principal's posture moved since the held one.
    pub(crate) fn disclosed(&self) -> Result<(DisclosureFingerprint, Arc<ReadView>), Error> {
        let posture = self.posture()?;
        let mut current = self.current.lock()?;
        if current.posture != posture {
            let Fenced { posture, view } = self.refenced(&current.view)?;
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
    pub(crate) fn snapshot_diff(&self, earlier: &Self) -> Result<Vec<RowDiff>, Error> {
        for _ in 0..2 {
            let from = earlier.view()?;
            let to = self.view()?;
            let answer = to.diff_from(&from);
            if !Arc::ptr_eq(&self.core, &earlier.core) {
                return Err(Error::ForeignView);
            }
            if self.core.rel.can_release(&[&from, &to], None)? {
                return Ok(answer?);
            }
        }
        Err(Error::ReleaseUnavailable)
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
        if matches!(self.fence, Fence::Attempt) {
            return Ok(self.held().why_merged(entity, aspect)?);
        }
        for _ in 0..2 {
            let view = self.refenced(&self.held())?.view;
            let answer = view.why_merged(entity, aspect)?;
            let source = answer
                .as_ref()
                .and_then(|field| field.source_branch)
                .unwrap_or(view.branch());
            if self.core.rel.can_release_across(&view, source)? {
                return Ok(answer);
            }
        }
        Err(Error::ReleaseUnavailable)
    }

    pub(crate) fn revisions<T: FieldType>(
        &self,
        entity: EntityId,
        field: FieldId,
        limit: usize,
    ) -> Result<Vec<FieldRevision<T>>, Error> {
        let layout = self.core.lowered.layout(entity.table())?;
        let slot = layout
            .slots
            .get(field.index())
            .ok_or(Error::unsupported(layout.name, "a declared field"))?;
        self.read(|view| {
            let mut revisions = Vec::new();
            if limit == 0 || !view.allows_on_branch(crate::Ability::Read)? {
                return Ok(revisions);
            }
            // The relational history includes changes to revealable envelopes.
            // Only typed revisions consume the limit. Continue from the last
            // candidate, skipping that commit because the walk is inclusive.
            let mut at = view.clone();
            let mut skip = 0;
            while revisions.len() < limit {
                let count = (limit - revisions.len()).saturating_add(skip);
                let commits = at.why_changed(entity, slot.aspect, count)?;
                let exhausted = commits.len() < count;
                for commit in commits.into_iter().skip(skip) {
                    at = view.revision(commit)?;
                    let Some(account) = at.commit_meta()? else {
                        continue;
                    };
                    let Some((_, fields)) = at.fields(entity, &[slot.aspect])? else {
                        continue;
                    };
                    let Some(verdict) = fields.into_iter().next() else {
                        continue;
                    };
                    let after = match super::observed(slot.disclosed(verdict)?.as_ref())? {
                        crate::Disclosed::Present(value) => Some(value),
                        crate::Disclosed::Absent => None,
                        crate::Disclosed::Withheld => continue,
                    };
                    let decision = at.why_merged(entity, slot.aspect)?.map(|m| m.decision);
                    revisions.push(FieldRevision::from_account(account, after, decision));
                }
                if exhausted {
                    break;
                }
                skip = 1;
            }
            Ok(revisions)
        })
    }
}
