//! Merging into the session's branch: a disclosed preview, an approval
//! minted only by the approving principal's own session, and the merge
//! itself; plus cherry-pick and revert. Previewing or landing a merge
//! needs `Merge` on the target branch itself and `Read` on the source;
//! approving needs `Approve` on the target. A preview is a function of
//! what the principal may see alone (S8): it names only the conflicts on
//! rows it may see on either side, and says nothing of the others, not
//! even how many there are. A merge meeting one of those refuses when it
//! is attempted, failing closed.

use worth_authz::{Ability, BranchOperation, GrantTarget};
use worth_id::{BranchId, CommitId, EntityId};
use worth_merge::MergePlanDigest;
use worth_query_decl::WorthEntity;
use worth_relational::{
    MergeConflict, MergeOptions, MergeReadiness, Reader, Receipt, ReplayAs, Resolutions,
};

use super::approval::MergeApproval;
use super::attributed::{self, FieldConflict, LandedEdge, LandedRow};
use super::branches::SessionBranches;
use super::changes::{RowChange, RowChanges};
use crate::diagnostics::TransactionKind;
use crate::home::Core;
use crate::lifecycle::FrontDoorOp;
use crate::Error;

/// What merging a source into the session's branch would do now, as the
/// principal may observe it.
#[derive(Clone, Debug)]
pub struct MergeReview {
    digest: MergePlanDigest,
    conflicts: Vec<MergeConflict>,
    fields: Vec<FieldConflict>,
    fast_forward: bool,
    up_to_date: bool,
    landed: Option<Landed>,
    readiness: MergeReadiness,
}

/// What a merge would land, as the principal may observe it.
#[derive(Clone, Debug)]
struct Landed {
    changes: Vec<RowChange>,
    rows: Vec<LandedRow>,
    edges: Vec<LandedEdge>,
}

impl MergeReview {
    /// The digest sealing the plan: the heads, the bases and every
    /// resolution.
    pub fn digest(&self) -> MergePlanDigest {
        self.digest
    }

    /// The conflicts on rows the principal may see on either side.
    pub fn conflicts(&self) -> &[MergeConflict] {
        &self.conflicts
    }

    /// The conflicts on declared fields, each named by its entity and field;
    /// resolve one with [`ChooseField`](crate::ChooseField).
    pub fn field_conflicts(&self) -> &[FieldConflict] {
        &self.fields
    }

    pub fn fast_forward(&self) -> bool {
        self.fast_forward
    }

    pub fn up_to_date(&self) -> bool {
        self.up_to_date
    }

    /// How ready the merge is under the target's policy, as the principal
    /// may know it: a gate passes or fails only when it reads all the
    /// gate decides, and is unknown otherwise.
    pub fn readiness(&self) -> &MergeReadiness {
        &self.readiness
    }

    /// Every row the merge would insert, update or remove on the target,
    /// as the principal may observe it, in entity order; `None` while a
    /// conflict it may see is unresolved. A conflict on rows it may not
    /// see is taken as kept on the target for this answer only, so the
    /// answer never tells whether there is one.
    pub fn landed(&self) -> Option<&[RowChange]> {
        self.landed.as_ref().map(|landed| &landed.changes[..])
    }

    /// The rows of `E` the merge would land, as [`Self::landed`] shows them.
    pub fn landed_of<E: WorthEntity>(&self) -> Option<Vec<RowChange>> {
        let landed = self.landed.as_ref()?;
        Some(
            (landed.changes.iter())
                .filter(|change| change.row == E::NAME)
                .copied()
                .collect(),
        )
    }

    /// Each declared field the merge would change, named, with its disclosed
    /// value on the target before, at the source head and merged, in entity
    /// order; `None` exactly when [`Self::landed`] is.
    pub fn landed_values(&self) -> Option<&[LandedRow]> {
        self.landed.as_ref().map(|landed| &landed.rows[..])
    }

    /// Each relation edge (an owner's included) the merge would add or
    /// remove, listed only when the principal may read both of its ends;
    /// `None` exactly when [`Self::landed`] is.
    pub fn landed_edges(&self) -> Option<&[LandedEdge]> {
        self.landed.as_ref().map(|landed| &landed.edges[..])
    }
}

impl<P> SessionBranches<'_, P> {
    /// What merging `source` into the session's branch would do under
    /// `resolutions`.
    pub fn preview_merge(
        &self,
        source: BranchId,
        resolutions: &Resolutions,
    ) -> Result<MergeReview, Error> {
        let target = self.session.branch()?;
        self.require(target, Ability::Enter)?;
        self.require(target, Ability::Merge)?;
        self.require(source, Ability::Enter)?;
        self.core().admit(FrontDoorOp::PreviewMerge)?;
        review(
            self.core(),
            self.session.reader(),
            (target, source),
            resolutions,
        )
    }

    /// Merges `source` into the session's branch three-way, every conflict
    /// settled by `resolutions`, refused unless the plan still has digest
    /// `expected` when one is given. The session principal is the actor;
    /// an approval counts only for exactly this target, source and plan.
    pub fn merge_branch(
        &self,
        source: BranchId,
        resolutions: &Resolutions,
        expected: Option<MergePlanDigest>,
        approval: Option<&MergeApproval>,
    ) -> Result<Receipt, Error> {
        let target = self.session.branch()?;
        self.require(target, Ability::Merge)?;
        self.require(source, Ability::Enter)?;
        let actor = self.session.reader();
        land(
            self.core(),
            actor,
            (target, source),
            (resolutions, expected, approval),
        )
    }

    /// Replays `commit`'s changes onto the session's branch.
    pub fn cherry_pick(&self, commit: CommitId) -> Result<Receipt, Error> {
        self.replay(TransactionKind::CherryPick, commit)
    }

    /// Commits the inverse of `commit` on the session's branch.
    pub fn revert_commit(&self, commit: CommitId) -> Result<Receipt, Error> {
        self.replay(TransactionKind::Revert, commit)
    }

    /// Replays `commit` onto the session's branch bound to the principal,
    /// from the session's branch itself for a revert and from the branch
    /// [`Self::source_of`] finds for a pick. The replay's own transaction
    /// decides read on that source, the commit's place in its history, the
    /// branch's direct-write protection and the write of every row it
    /// lands, all at the commit fence.
    fn replay(&self, kind: TransactionKind, commit: CommitId) -> Result<Receipt, Error> {
        let target = self.session.branch()?;
        self.require(target, Ability::Commit)?;
        let reverting = kind == TransactionKind::Revert;
        let source = match reverting {
            true => target,
            false => self.source_of(target, commit)?,
        };
        let (core, actor) = (self.core(), self.session.reader());
        let principal = actor.principal();
        let by = Some(ReplayAs {
            actor: principal,
            source,
        });
        let actor = (kind, principal);
        let mut refusal = None;
        let mut note = |tx: &mut worth_relational::Tx| {
            crate::write::settle_movement(core, tx, principal, &mut refusal)
        };
        let replayed = match reverting {
            true => core.rel.revert_commit(target, commit, by, Some(&mut note)),
            false => core.rel.cherry_pick(target, commit, by, Some(&mut note)),
        };
        let receipt = replayed.map_err(|refused| match refusal.take() {
            Some(refusal) => refusal,
            None => unknown_or(refused, commit, (principal, source)),
        })?;
        core.announce(actor, target, &receipt)?;
        Ok(receipt)
    }

    /// `branch`, when its history holds `commit` and the principal may
    /// read it; otherwise `UnknownCommit`, whether the commit is
    /// absent, elsewhere or unreadable.
    fn holder(&self, branch: BranchId, commit: CommitId) -> Result<BranchId, Error> {
        let opened = (self.core()).try_open_view(branch, self.session.reader(), Some(commit))?;
        match opened {
            Some(_) => Ok(branch),
            None => Err(worth_relational::Error::UnknownCommit(commit).into()),
        }
    }

    /// The branch a cherry-pick of `commit` onto `target` takes it from:
    /// `target` itself when its history holds it, else a branch the
    /// principal may read that holds it and may be merged from. Read here
    /// only chooses the branch to name; the pick's own transaction decides
    /// it again.
    fn source_of(&self, target: BranchId, commit: CommitId) -> Result<BranchId, Error> {
        if let Ok(own) = self.holder(target, commit) {
            return Ok(own);
        }
        let mut forbidden = None;
        for branch in self.core().rel.branches()? {
            let Ok(source) = self.holder(branch.id(), commit) else {
                continue;
            };
            match self.core().permits(source, BranchOperation::MergeAsSource) {
                Ok(()) => return Ok(source),
                Err(refused) => forbidden = Some(refused),
            }
        }
        Err(forbidden.unwrap_or(worth_relational::Error::UnknownCommit(commit).into()))
    }
}

/// A replay's refusal as the caller learns it: a commit outside the
/// source's history and a source the principal may not read are both
/// `UnknownCommit`, so an unreadable commit and an absent one
/// refuse alike.
fn unknown_or(
    refused: worth_relational::Error,
    commit: CommitId,
    (principal, source): (EntityId, BranchId),
) -> Error {
    use worth_relational::Error as Rel;
    let unreadable = |refused: &Rel| {
        matches!(refused, Rel::Authz(worth_authz::Error::MissingRight {
            principal: who,
            ability: Ability::Enter,
            target: GrantTarget::Branch(branch),
        }) if *who == principal && *branch == source)
    };
    match matches!(refused, Rel::UnknownCommit(_)) || unreadable(&refused) {
        true => Rel::UnknownCommit(commit).into(),
        false => refused.into(),
    }
}

/// The disclosed review of merging `source` into `target`: worked out in
/// memory on one root, landing nothing and forking nothing. The conflicts
/// it names are those on entities the principal may read on either side;
/// every other one is taken as kept on the target for its landing only.
fn review(
    core: &Core,
    reader: Reader,
    (target, source): (BranchId, BranchId),
    resolutions: &Resolutions,
) -> Result<MergeReview, Error> {
    // One root for the landing and its readiness: neither moves with a
    // commit landing between them.
    let (landing, readiness) = core
        .rel
        .review_merge((target, source), resolutions, reader)?;
    let preview = landing.preview;
    let landed = match landing.landed {
        None => None,
        Some(landing) => {
            let mut changes = RowChanges::default();
            for row in &landing.rows {
                let shown = (row.before.is_some(), row.after.is_some());
                changes.note_row(core, (row.entity, row.aspect), shown);
            }
            Some(Landed {
                changes: changes.into_changes(),
                rows: attributed::landed_rows(core, landing.rows)?,
                edges: attributed::landed_edges(core, landing.edges),
            })
        }
    };
    Ok(MergeReview {
        digest: preview.digest,
        fields: attributed::field_conflicts(core, &preview.conflicts),
        conflicts: preview.conflicts,
        fast_forward: preview.fast_forward,
        up_to_date: preview.up_to_date,
        landed,
        readiness,
    })
}

/// Lands `source` on `target` as `actor`; an approval counts only for
/// exactly this target, source and plan.
fn land(
    core: &Core,
    actor: Reader,
    (target, source): (BranchId, BranchId),
    (resolutions, expected, approval): Plan<'_>,
) -> Result<Receipt, Error> {
    let approver = match approval {
        None => None,
        Some(approval)
            if approval.target == target
                && approval.source == source
                && expected == Some(approval.digest) =>
        {
            Some(approval.approver)
        }
        Some(_) => return Err(worth_relational::Error::MergePlanChanged.into()),
    };
    let options = MergeOptions {
        resolutions: resolutions.clone(),
        expected,
        actor: Some(actor.principal()),
        approver,
    };
    let mut refusal = None;
    let receipt = core
        .rel
        .merge_branch(
            target,
            source,
            &options,
            Some(&mut |tx| {
                crate::write::settle_movement(core, tx, actor.principal(), &mut refusal)
            }),
        )
        .map_err(|refused| refusal.take().unwrap_or(refused.into()))?;
    let actor = (TransactionKind::Merge, actor.principal());
    core.announce(actor, target, &receipt)?;
    Ok(receipt)
}

/// What a merge lands: its resolutions, the plan digest it expects and
/// the approval it presents.
type Plan<'a> = (
    &'a Resolutions,
    Option<MergePlanDigest>,
    Option<&'a MergeApproval>,
);
