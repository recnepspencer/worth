//! A durable merge session: its conflicts resolved one at a time, then sealed.

use std::marker::PhantomData;

use crate::application_home::{HomeReviewChoice, HomeReviewEntry, HomeReviewId, HomeReviewPhase};
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::branch_merge::{
    WorthQueryConflictSubject, WorthQueryLifecycleResolution, WorthQueryRecordedResolution,
    WorthQueryRelationResolution, WorthQueryResolutionChoice, WorthQueryViolatedRule,
};

use super::super::audit_trail::{BranchAuditOperation as Operation, BranchLabel};
use super::super::decision::{operate, BranchOperation};
use super::super::BranchDenial;
use super::proposal::MergeProposal;
use super::session_choice::{
    FieldResolution, LifecycleConflict, MergeConflict, NamingResolution, RelationConflict,
    UnresolvedConflict,
};
use super::{MergeReviewId, ReviewHandleHome};
use crate::program::{InstallableProgram, Session};

/// Conflicts remain.
pub struct Open;
/// Every conflict is resolved and the draft is sealed.
pub struct Resolved;

/// One merge's durable resolution state, as this handle last saw it.
///
/// Reading a session needs the ability to read branches; resolving, sealing,
/// submitting and cancelling it need the merge ability, and each is audited.
///
/// The session is the Home's: a handle is a view at one session revision.
/// Every transition names that revision, so of two handles at the same one,
/// only the first to act moves the session; the other is refused and resumes.
///
/// A session must be sealed before it is submitted or completed:
///
/// ```
/// use worth_query_host::{facade::branches::{MergeSession, Resolved}, InstallableProgram, Session};
/// fn submit<P: InstallableProgram>(sealed: MergeSession<P::Schema, Resolved>, agent: &Session<'_, P>) {
///     let _ = sealed.submit_proposal(agent);
/// }
/// ```
///
/// ```compile_fail,E0599
/// use worth_query_host::{facade::branches::{MergeSession, Open}, InstallableProgram, Session};
/// fn early<P: InstallableProgram>(open: MergeSession<P::Schema, Open>, agent: &Session<'_, P>) {
///     let _ = open.submit_proposal(agent);
/// }
/// ```
///
/// ```compile_fail,E0599
/// use worth_query_host::facade::branches::{MergeSession, Open, ProductRevision, BranchRequestKey};
/// use worth_query_host::{InstallableProgram, Session};
/// fn early<P: InstallableProgram>(
///     open: MergeSession<P::Schema, Open>,
///     agent: &Session<'_, P>,
///     key: BranchRequestKey,
///     at: ProductRevision,
/// ) {
///     let _ = open.complete(agent, at, key);
/// }
/// ```
///
/// A moved session is gone:
///
/// ```compile_fail,E0382
/// use worth_query_host::{facade::branches::{MergeSession, Open}, InstallableProgram, Session};
/// fn twice<P: InstallableProgram>(open: MergeSession<P::Schema, Open>, agent: &Session<'_, P>) {
///     let _ = open.seal(agent);
///     let _ = open.seal(agent);
/// }
/// ```
#[must_use = "dropping the handle keeps the session; resume it by its id"]
pub struct MergeSession<Schema, State> {
    pub(super) id: HomeReviewId,
    pub(super) revision: u64,
    home: ReviewHandleHome,
    pub(super) state: PhantomData<fn() -> (Schema, State)>,
}

impl<Schema, State> MergeSession<Schema, State> {
    pub(super) fn at(entry: &HomeReviewEntry, home: ReviewHandleHome) -> Self {
        Self {
            id: entry.id,
            revision: entry.revision,
            home,
            state: PhantomData,
        }
    }

    pub const fn id(&self) -> MergeReviewId {
        MergeReviewId(self.id)
    }

    /// The session revision this handle acts at.
    pub const fn session_revision(&self) -> u64 {
        self.revision
    }
}

impl<Schema: ApplicationSchema + 'static> MergeSession<Schema, Open> {
    /// The next conflict, or none once every conflict has a side.
    pub fn next_unresolved<P: InstallableProgram<Schema = Schema>>(
        &mut self,
        agent: &Session<'_, P>,
    ) -> Result<Option<MergeConflict<Schema>>, BranchDenial> {
        self.home.require(agent.home.holds())?;
        operate(agent, |operation| {
            operation.admit_reading()?;
            let entry = operation.current_review(self.id, self.revision, HomeReviewPhase::Open)?;
            let heads = operation.pinned_heads(&entry)?;
            operation
                .next_review_conflict(&entry, &heads)?
                .map(|(index, conflict)| {
                    MergeConflict::of(UnresolvedConflict {
                        review: self.id,
                        revision: self.revision,
                        home: self.home.clone(),
                        index,
                        conflict,
                        schema: PhantomData,
                    })
                    .ok_or(BranchDenial::ReviewUnreadable)
                })
                .transpose()
        })
    }

    /// Record the side `resolution` keeps. Refused once another handle moved
    /// the session past the revision the conflict was read at.
    pub fn resolve_field<P: InstallableProgram<Schema = Schema>>(
        &mut self,
        agent: &Session<'_, P>,
        resolution: FieldResolution<Schema>,
    ) -> Result<(), BranchDenial> {
        self.home.require_same(&resolution.home)?;
        self.resolve_at(
            agent,
            (resolution.review, resolution.revision),
            resolution.index,
            WorthQueryResolutionChoice::Value(resolution.side),
        )
    }

    /// Record a typed lineage choice under the session revision that exposed it.
    pub fn resolve_naming<P: InstallableProgram<Schema = Schema>>(
        &mut self,
        agent: &Session<'_, P>,
        resolution: NamingResolution<Schema>,
    ) -> Result<(), BranchDenial> {
        self.home.require_same(&resolution.home)?;
        self.resolve_at(
            agent,
            (resolution.review, resolution.revision),
            resolution.index,
            WorthQueryResolutionChoice::Naming(resolution.posture),
        )
    }

    /// Record the chosen edge or replacement payload for a relation conflict.
    pub fn resolve_relation<P: InstallableProgram<Schema = Schema>>(
        &mut self,
        agent: &Session<'_, P>,
        conflict: RelationConflict<Schema>,
        resolution: WorthQueryRelationResolution,
    ) -> Result<(), BranchDenial> {
        let conflict = conflict.choose(resolution.clone())?;
        self.resolve_conflict(
            agent,
            conflict,
            WorthQueryResolutionChoice::Relation(resolution),
        )
    }

    /// Decide whether the deletion or the modification survives.
    pub fn resolve_lifecycle<P: InstallableProgram<Schema = Schema>>(
        &mut self,
        agent: &Session<'_, P>,
        conflict: LifecycleConflict<Schema>,
        resolution: WorthQueryLifecycleResolution,
    ) -> Result<(), BranchDenial> {
        let conflict = conflict.choose(resolution)?;
        self.resolve_conflict(
            agent,
            conflict,
            WorthQueryResolutionChoice::Lifecycle(resolution),
        )
    }

    fn resolve_conflict<P: InstallableProgram<Schema = Schema>>(
        &mut self,
        agent: &Session<'_, P>,
        conflict: UnresolvedConflict<Schema>,
        choice: WorthQueryResolutionChoice,
    ) -> Result<(), BranchDenial> {
        self.home.require_same(&conflict.home)?;
        self.resolve_at(
            agent,
            (conflict.review, conflict.revision),
            conflict.index,
            choice,
        )
    }

    fn resolve_at<P: InstallableProgram<Schema = Schema>>(
        &mut self,
        agent: &Session<'_, P>,
        (review, revision): (HomeReviewId, u64),
        index: u32,
        choice: WorthQueryResolutionChoice,
    ) -> Result<(), BranchDenial> {
        self.home.require(agent.home.holds())?;
        if review != self.id {
            return Err(BranchDenial::ReviewNotFound);
        }
        if revision != self.revision {
            return Err(BranchDenial::ReviewRevisionMoved {
                current: self.revision,
            });
        }
        let encoded = WorthQueryRecordedResolution::encode(&choice)
            .and_then(|choice| HomeReviewChoice::new(choice.bytes()))
            .ok_or(BranchDenial::ConflictNotResolvable)?;
        self.revision = operate(agent, |operation| {
            operation.mutate_review(Operation::ResolveConflict, self.id, || {
                let at = (self.id, self.revision);
                let choice = (index, encoded);
                let author = operation.custody_principal();
                Ok((operation.custody()).resolve(operation.execution, at, choice, author)?)
            })
        })?;
        Ok(())
    }

    /// Seal the validated draft and submit it for approval. The review id can
    /// resume either durable phase if the operation is interrupted.
    pub fn seal_and_submit<P: InstallableProgram<Schema = Schema>>(
        self,
        agent: &Session<'_, P>,
    ) -> Result<MergeProposal<Schema>, BranchDenial> {
        self.seal(agent)
            .map_err(|(_, denial)| denial)?
            .submit_proposal(agent)
            .map_err(|(_, denial)| denial)
    }

    /// Fix the resolved draft and its review digest. Refuses while any conflict
    /// remains, and returns the session unchanged with the refusal.
    pub fn seal<P: InstallableProgram<Schema = Schema>>(
        self,
        agent: &Session<'_, P>,
    ) -> Result<MergeSession<Schema, Resolved>, (Self, BranchDenial)> {
        if let Err(denial) = self.home.require(agent.home.holds()) {
            return Err((self, denial));
        }
        let sealed = operate(agent, |operation| {
            operation.mutate_review(Operation::SealReview, self.id, || {
                let phase = HomeReviewPhase::Open;
                let entry = operation.current_review(self.id, self.revision, phase)?;
                if entry.resolutions.len() != entry.opening.conflicts as usize {
                    return Err(BranchDenial::ConflictsRemain);
                }
                let heads = operation.pinned_heads(&entry)?;
                let draft = operation.review_draft(&entry, &heads)?;
                if draft.resolved.conflicts().iter().any(|conflict| {
                    matches!(
                        conflict.subject(),
                        WorthQueryConflictSubject::Invariant {
                            rule: WorthQueryViolatedRule::AcyclicityViolation,
                        }
                    )
                }) {
                    return Err(BranchDenial::AcyclicityViolation);
                }
                let packet = draft.packet(&entry, &heads, None);
                let digest = packet
                    .ok_or(BranchDenial::ConflictsRemain)?
                    .digest()
                    .bytes();
                let at = (self.id, self.revision);
                let author = operation.custody_principal();
                Ok((operation.custody()).seal(operation.execution, at, digest, author)?)
            })
        });
        match sealed {
            Ok(revision) => Ok(MergeSession {
                id: self.id,
                revision,
                home: self.home,
                state: PhantomData,
            }),
            Err(denial) => Err((self, denial)),
        }
    }
}

impl<Schema: ApplicationSchema + 'static> MergeSession<Schema, Resolved> {
    /// Submit the sealed draft for approval. Nothing on the target moves.
    pub fn submit_proposal<P: InstallableProgram<Schema = Schema>>(
        self,
        agent: &Session<'_, P>,
    ) -> Result<MergeProposal<Schema>, (Self, BranchDenial)> {
        if let Err(denial) = self.home.require(agent.home.holds()) {
            return Err((self, denial));
        }
        let submitted = operate(agent, |operation| {
            operation.mutate_review(Operation::SubmitProposal, self.id, || {
                let at = (self.id, self.revision);
                let author = operation.custody_principal();
                Ok((operation.custody()).submit(operation.execution, at, author)?)
            })
        });
        match submitted {
            Ok(revision) => Ok(MergeProposal::at_revision(self.id, revision)),
            Err(denial) => Err((self, denial)),
        }
    }
}

impl<Schema: ApplicationSchema + 'static, State> MergeSession<Schema, State> {
    /// End the session. Refused once another handle moved it on.
    pub fn cancel<P: InstallableProgram<Schema = Schema>>(
        self,
        agent: &Session<'_, P>,
    ) -> Result<(), (Self, BranchDenial)> {
        if let Err(denial) = self.home.require(agent.home.holds()) {
            return Err((self, denial));
        }
        let cancelled = operate(agent, |operation| {
            operation.cancel_review((self.id, self.revision))
        });
        cancelled.map_err(|denial| (self, denial))
    }
}

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    /// Change a review as the operation's principal, which needs the merge
    /// ability, and audit it. Answers the review's revision after it.
    fn mutate_review(
        &self,
        operation: Operation,
        review: HomeReviewId,
        change: impl FnOnce() -> Result<u64, BranchDenial>,
    ) -> Result<u64, BranchDenial> {
        let mut revision = None;
        self.audited(operation, BranchLabel::Reviewed(review), || {
            self.admit_whole()?;
            revision = Some(change()?);
            Ok(())
        })?;
        revision.ok_or(BranchDenial::ReviewUnreadable)
    }

    /// End a review at the revision its handle saw.
    pub(super) fn cancel_review(
        &self,
        (review, revision): (HomeReviewId, u64),
    ) -> Result<(), BranchDenial> {
        let environments = self.session.home.environments();
        let _turn = environments.lifecycle();
        let cancelled = self.mutate_review(Operation::CancelReview, review, || {
            self.custody()
                .cancel(self.execution, (review, revision))
                .map_err(BranchDenial::from)
        });
        cancelled?;
        let entry = self.custody().review(review)?;
        self.retire_review_branch(&entry)
    }

    /// The review at `revision` and in `phase`, as its Home recorded it.
    pub(super) fn current_review(
        &self,
        id: HomeReviewId,
        revision: u64,
        phase: HomeReviewPhase,
    ) -> Result<HomeReviewEntry, BranchDenial> {
        let entry = self.custody().review(id)?;
        if entry.revision != revision {
            return Err(BranchDenial::ReviewRevisionMoved {
                current: entry.revision,
            });
        }
        match entry.phase == phase {
            true => Ok(entry),
            false => Err(BranchDenial::from_review_phase(entry.phase)),
        }
    }
}
