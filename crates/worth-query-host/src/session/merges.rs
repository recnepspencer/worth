//! Merging into the session's branch: a disclosed preview, an approval
//! minted only by the approving principal's own session, and the merge
//! itself; plus cherry-pick and revert. Previewing or landing a merge
//! needs `Merge` on the target branch itself and `Read` on the source;
//! approving needs `Approve` on the target. A preview names only the
//! conflicts the principal may see on either side.

use worth_authz::{Ability, BranchOperation, GrantTarget};
use worth_id::{BranchId, CommitId, EntityId};
use worth_merge::MergePlanDigest;
use worth_query_decl::WorthEntity;
use worth_relational::{MergeConflict, MergeOptions, Receipt, ReplayAs, Resolutions};

use super::branches::SessionBranches;
use super::changes::{RowChange, RowChanges};
use crate::diagnostics::TransactionKind;
use crate::home::Core;
use crate::journal;
use crate::lifecycle::FrontDoorOp;
use crate::Error;

/// What merging a source into the session's branch would do now, as the
/// principal may observe it.
#[derive(Clone, Debug)]
pub struct MergeReview {
    digest: MergePlanDigest,
    conflicts: Vec<MergeConflict>,
    withheld: usize,
    fast_forward: bool,
    up_to_date: bool,
    landed: Option<Vec<RowChange>>,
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

    /// How many conflicts lie on rows the principal may not see; the
    /// merge lands only once someone who may see them resolves them.
    pub fn withheld(&self) -> usize {
        self.withheld
    }

    pub fn fast_forward(&self) -> bool {
        self.fast_forward
    }

    pub fn up_to_date(&self) -> bool {
        self.up_to_date
    }

    /// Every row the merge would insert, update or remove on the target,
    /// as the principal may observe it, in entity order; `None` while a
    /// conflict is unresolved, so the merge would not land.
    pub fn landed(&self) -> Option<&[RowChange]> {
        self.landed.as_deref()
    }

    /// The rows of `E` the merge would land, as [`Self::landed`] shows them.
    pub fn landed_of<E: WorthEntity>(&self) -> Option<Vec<RowChange>> {
        let rows = self.landed.as_ref()?;
        Some(
            rows.iter()
                .filter(|change| change.row == E::NAME)
                .copied()
                .collect(),
        )
    }
}

/// One principal's approval of one merge plan, minted by its own session:
/// a merge presents it, and cannot claim an approver otherwise.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MergeApproval {
    target: BranchId,
    source: BranchId,
    digest: MergePlanDigest,
    approver: EntityId,
}

impl MergeApproval {
    pub fn approver(&self) -> EntityId {
        self.approver
    }

    pub fn digest(&self) -> MergePlanDigest {
        self.digest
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
            self.session.principal(),
            (target, source),
            resolutions,
        )
    }

    /// Approves merging `source` into `target` under the plan `digest`,
    /// as the session's principal.
    pub fn approve(
        &self,
        target: BranchId,
        source: BranchId,
        digest: MergePlanDigest,
    ) -> Result<MergeApproval, Error> {
        self.require(target, Ability::Approve)?;
        self.require(source, Ability::Enter)?;
        Ok(MergeApproval {
            target,
            source,
            digest,
            approver: self.session.principal(),
        })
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
        let actor = self.session.principal();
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
        let (core, principal) = (self.core(), self.session.principal());
        let by = Some(ReplayAs {
            actor: principal,
            source,
        });
        let actor = (kind, principal);
        let mut note = |tx: &mut worth_relational::Tx| noted(core, tx, actor);
        let replayed = match reverting {
            true => core.rel.revert_commit(target, commit, by, Some(&mut note)),
            false => core.rel.cherry_pick(target, commit, by, Some(&mut note)),
        };
        let receipt =
            replayed.map_err(|refused| unknown_or(refused, commit, (principal, source)))?;
        journal::announce(core, actor, target, &receipt)?;
        Ok(receipt)
    }

    /// `branch`, when its history holds `commit` and the principal may
    /// read it; otherwise `UnknownCommit`, whether the commit is
    /// absent, elsewhere or unreadable.
    fn holder(&self, branch: BranchId, commit: CommitId) -> Result<BranchId, Error> {
        let principal = self.session.principal();
        let held = match self.core().fenced_read(branch, principal, Some(commit)) {
            Ok(fenced) => fenced.view.allows_on_branch(Ability::Enter)?,
            Err(Error::Relational(refused))
                if matches!(*refused, worth_relational::Error::UnknownCommit(_)) =>
            {
                false
            }
            Err(other) => return Err(other),
        };
        match held {
            true => Ok(branch),
            false => Err(worth_relational::Error::UnknownCommit(commit).into()),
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

/// Journals the commit a spine operation makes, inside it.
fn noted(
    core: &Core,
    tx: &mut worth_relational::Tx,
    actor: (TransactionKind, EntityId),
) -> Result<(), worth_relational::Error> {
    journal::note(core, tx, actor, None)
        .map_err(|_| worth_relational::Error::Schema("the commit journal refused"))
}

/// The disclosed review of merging `source` into `target`: worked out in
/// memory, landing nothing and forking nothing. The preview and the two
/// fenced reads are separate reads of the branches, not one root: a
/// conflict is listed only when the principal may read its entity in one
/// of the fenced reads, which come last, so a commit landing in between
/// can leave the review out of date but never over-disclose it.
fn review(
    core: &Core,
    principal: EntityId,
    (target, source): (BranchId, BranchId),
    resolutions: &Resolutions,
) -> Result<MergeReview, Error> {
    let landing = core
        .rel
        .preview_landing(target, source, resolutions, principal)?;
    let preview = landing.preview;
    let (into, from) = (
        core.fenced_read(target, principal, None)?.view,
        core.fenced_read(source, principal, None)?.view,
    );
    let mut conflicts = Vec::new();
    let mut withheld = 0;
    for conflict in preview.conflicts {
        let entity = conflict.entity();
        match into.exists(entity)? || from.exists(entity)? {
            true => conflicts.push(conflict),
            false => withheld += 1,
        }
    }
    let landed = landing.landed.map(|diffs| {
        let mut rows = RowChanges::default();
        for diff in &diffs {
            rows.note(core, diff);
        }
        rows.into_changes()
    });
    Ok(MergeReview {
        digest: preview.digest,
        conflicts,
        withheld,
        fast_forward: preview.fast_forward,
        up_to_date: preview.up_to_date,
        landed,
    })
}

/// Lands `source` on `target` as `actor`; an approval counts only for
/// exactly this target, source and plan.
fn land(
    core: &Core,
    actor: EntityId,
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
        actor: Some(actor),
        approver,
    };
    let actor = (TransactionKind::Merge, actor);
    let receipt = core.rel.merge_branch(
        target,
        source,
        &options,
        Some(&mut |tx| noted(core, tx, actor)),
    )?;
    journal::announce(core, actor, target, &receipt)?;
    Ok(receipt)
}

/// What a merge lands: its resolutions, the plan digest it expects and
/// the approval it presents.
type Plan<'a> = (
    &'a Resolutions,
    Option<MergePlanDigest>,
    Option<&'a MergeApproval>,
);
