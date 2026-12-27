//! Immutable directed decisions. Every generation reopens the same reference
//! and checks coverage before consulting history, even for clean selections.
use super::{plan::Plan, CommitNote, ReplayAs, Replayed};
use crate::{CommitPreview, Error, Home, Shared};
use std::sync::{Arc, Weak};
use worth_authz::{Ability, BranchOperation, BranchProtection, GrantTarget};
use worth_id::{BranchId, CommitId, Derivation, Domain};
use worth_merge::ApprovalDigest;
use worth_relational::{
    admit, AuthorityPosture, BranchRef, CherryPickOp, ConflictKind, GatePass, MergeConflict,
    ReadView, Reader, ReplayReview, Resolutions, RevertCommitOp, Side, Tx,
};

struct Basis {
    home: Weak<Shared>,
    target: BranchRef,
    protection: BranchProtection,
    posture: AuthorityPosture,
    reader: Reader,
    selected: CommitId,
}

struct Decision {
    rows: Vec<MergeConflict>,
    side: Side,
}

/// A disclosed selection and its remaining disputes. No branch or durable
/// review is created. Every decision refers to an issued conflict.
pub struct RevertPlan {
    basis: Arc<Basis>,
    before: CommitId,
    decisions: Vec<Arc<Decision>>,
    conflicts: Vec<MergeConflict>,
    digest: ApprovalDigest,
}

impl Home {
    /// Settle the selected first-parent delta privately. A pick has no
    /// resolution choices. A dispute refuses the entire candidate.
    pub fn review_cherry_pick(
        &self,
        target: BranchId,
        selected: CommitId,
        by: ReplayAs,
        note: Option<CommitNote<'_>>,
    ) -> Result<CommitPreview, Error> {
        let pass = admit::<CherryPickOp>(&self.shared.admission)?;
        let mut tx = self.begin_tx(&pass, target, Some(by.actor))?;
        let pair = worth_id::BranchMergePair {
            target,
            source: by.source,
        };
        let (head, source) = match self.views_of(tx.opening_root(), pair, by.actor) {
            Err(Error::UnknownBranch(_)) => return Err(Error::UnknownCommit(selected)),
            other => other?,
        };
        for view in [&head, &source] {
            if !view.has_unrestricted_read_disclosure(true)? {
                return Err(Error::UnknownCommit(selected));
            }
            tx.fence_group_access(view.audience())?;
        }
        self.release_after(crate::ReleaseFence::Review(&[&head, &source]), None, || {
            let plan = self.plan_replay(
                &pass,
                tx,
                (selected, Replayed::Pick),
                Some(by),
                &Resolutions::new(),
                Some((&head, &source)),
            );
            let plan = match plan {
                Err(Error::Authz(_)) => return Err(Error::UnknownCommit(selected)),
                other => other?,
            };
            if by.source != target {
                source
                    .branch_protection()?
                    .require(BranchOperation::MergeAsSource, by.source)?;
            }
            let plan = plan.finish(note)?;
            self.preview_replay(
                ReplayReview::CherryPick(&pass),
                plan.tx,
                (by.actor, by.source),
                plan.node,
            )
        })
    }

    pub fn review_revert(
        &self,
        branch: BranchId,
        selected: CommitId,
        reader: Reader,
    ) -> Result<RevertPlan, Error> {
        let pass = admit::<RevertCommitOp>(&self.shared.admission)?;
        let opening = self.begin_tx(&pass, branch, Some(reader));
        if matches!(opening, Err(Error::UnknownBranch(_))) {
            return Err(Error::UnknownCommit(selected));
        }
        let mut tx = opening?;
        let head = ReadView::at(
            self.schema().clone(),
            tx.opening_root().clone(),
            reader.on(branch, self.now()?),
            None,
        )?;
        let basis = Arc::new(Basis {
            home: Arc::downgrade(&self.shared),
            target: tx.opening_ref(),
            protection: tx.protection(branch)?,
            posture: head.posture()?,
            reader,
            selected,
        });
        basis.issue(self, &pass, tx, Vec::new())
    }
}

impl Basis {
    fn open(&self, home: &Home, pass: &GatePass<RevertCommitOp>) -> Result<Tx, Error> {
        if !self.home.ptr_eq(&Arc::downgrade(&home.shared)) {
            return Err(Error::MergePlanChanged);
        }
        let branch = self.target.id;
        let mut tx = home.begin_tx(pass, branch, Some(self.reader))?;
        if tx.opening_ref() != self.target || tx.protection(branch)? != self.protection {
            return Err(Error::MergePlanChanged);
        }
        Ok(tx)
    }

    fn fenced<T, E: From<Error>>(
        &self,
        home: &Home,
        mut tx: Tx,
        run: impl FnOnce(Tx, &ReadView) -> Result<T, E>,
    ) -> Result<T, E> {
        let root = tx.opening_root();
        let branch = self.target.id;
        let audience = self.reader.on(branch, home.now()?);
        let view = ReadView::at(home.schema().clone(), root.clone(), audience, None)?;
        if !view.has_unrestricted_read_disclosure(true)? {
            return Err(Error::UnknownCommit(self.selected).into());
        }
        if self.posture != view.posture()? {
            return Err(Error::MergePlanChanged.into());
        }
        tx.fence_group_access(audience)?;
        home.release_after(crate::ReleaseFence::Review(&[&view]), None, || {
            run(tx, &view)
        })
    }

    fn resolve_rows(
        &self,
        home: &Home,
        pass: &GatePass<RevertCommitOp>,
        mut tx: Tx,
        decisions: &[Arc<Decision>],
        head: &ReadView,
    ) -> Result<(Plan, Resolutions), Error> {
        let mut choices = Resolutions::new();
        let actor = self.reader.principal();
        let source = self.target.id;
        if !decisions.is_empty() {
            tx.require_branch_ability((actor, home.now()?), source, Ability::Commit)?;
        }
        for decision in decisions {
            for row in &decision.rows {
                if row.row_key().bundled()
                    && let Ok(aspect) = tx.schema().aspect(row.aspect())
                    && let Some(ability) = aspect
                        .manual_rule()
                        .and_then(|rule| rule.resolution_ability())
                {
                    let ability = Ability::Custom(ability);
                    if !tx.permits(ability, row.entity())? {
                        return Err(worth_authz::Error::MissingRight {
                            principal: actor,
                            ability,
                            target: GrantTarget::Entity(row.entity()),
                        }
                        .into());
                    }
                    tx.require(ability, row.entity());
                }
                choices.choose(row, decision.side);
            }
        }
        let result = home.plan_replay(
            pass,
            tx,
            (self.selected, Replayed::Revert),
            Some(ReplayAs {
                actor: self.reader,
                source,
            }),
            &choices,
            Some((head, head)),
        );
        let plan = match result {
            Err(Error::Authz(_)) => return Err(Error::UnknownCommit(self.selected)),
            other => other?,
        };
        if plan
            .conflicts
            .iter()
            .any(|c| choices.choice(&c.row_key()).is_some())
        {
            return Err(Error::MergePlanChanged);
        }
        Ok((plan, choices))
    }

    fn issue(
        self: &Arc<Self>,
        home: &Home,
        pass: &GatePass<RevertCommitOp>,
        tx: Tx,
        decisions: Vec<Arc<Decision>>,
    ) -> Result<RevertPlan, Error> {
        self.fenced(home, tx, |tx, head| {
            let (plan, choices) = self.resolve_rows(home, pass, tx, &decisions, head)?;
            // A structural choice can consume another dispute (e.g. remove
            // its endpoint). With each earlier group omitted, that group
            // must still be offered in the resulting closure.
            let structural = decisions
                .iter()
                .flat_map(|d| &d.rows)
                .any(|r| r.kind() != ConflictKind::BothModified || !r.row_key().bundled());
            for (i, prior) in decisions
                .iter()
                .enumerate()
                .take_while(|(i, _)| structural && i + 1 < decisions.len())
            {
                let mut others = decisions.clone();
                others.remove(i);
                let tx = home.begin_on(
                    pass,
                    plan.tx.opening_root().clone(),
                    self.target.id,
                    Some(self.reader),
                )?;
                let (without, _) = self.resolve_rows(home, pass, tx, &others, head)?;
                if !prior.rows.iter().all(|r| without.conflicts.contains(r)) {
                    return Err(Error::MergePlanChanged);
                }
            }
            let target = self.target;
            let id = home.home_id();
            let ordered = choices
                .plan(id, target.head, plan.before, &[self.selected])?
                .resolutions_digest();
            let digest = Derivation::new(Domain::MergePlan)
                .framed(b"reviewed-revert/v1")
                .fixed(&id.to_bytes())
                .u64(target.id.get())
                .fixed(&target.head.to_bytes())
                .u64(target.movement_generation)
                .u64(u64::from(target.is_speculative()))
                .fixed(&self.selected.to_bytes())
                .fixed(&plan.before.to_bytes())
                .fixed(&home.schema().invariant_digest().to_bytes())
                .fixed(ordered.as_bytes())
                .finish();
            Ok(RevertPlan {
                basis: self.clone(),
                before: plan.before,
                decisions,
                conflicts: plan.conflicts,
                digest: ApprovalDigest::from_bytes(digest),
            })
        })
    }
}

impl RevertPlan {
    pub fn selected(&self) -> CommitId {
        self.basis.selected
    }
    pub fn current(&self) -> CommitId {
        self.basis.target.head
    }
    pub fn before(&self) -> CommitId {
        self.before
    }
    pub fn conflicts(&self) -> &[MergeConflict] {
        &self.conflicts
    }
    pub fn digest(&self) -> ApprovalDigest {
        self.digest
    }

    /// An edit/delete choice always covers every disputed aspect.
    pub fn choose(&self, home: &Home, conflict: &MergeConflict, side: Side) -> Result<Self, Error> {
        if !self.conflicts.contains(conflict) || conflict.kind() == ConflictKind::Law {
            return Err(Error::MergePlanChanged);
        }
        let rows = if conflict.edited_side().is_some() {
            self.conflicts
                .iter()
                .filter(|c| c.edited_side().is_some() && c.entity() == conflict.entity())
                .copied()
                .collect()
        } else {
            vec![*conflict]
        };
        let mut decisions = self.decisions.clone();
        decisions.push(Arc::new(Decision { rows, side }));
        let pass = admit::<RevertCommitOp>(&home.shared.admission)?;
        let tx = self.basis.open(home, &pass)?;
        self.basis.issue(home, &pass, tx, decisions)
    }

    /// One root and one purpose for all three historical projections.
    pub fn with_sides<T, E: From<Error>>(
        &self,
        home: &Home,
        read: impl FnOnce([ReadView; 3]) -> Result<T, E>,
    ) -> Result<T, E> {
        let pass = admit::<RevertCommitOp>(&home.shared.admission)?;
        let tx = self.basis.open(home, &pass)?;
        self.basis.fenced(home, tx, |tx, head| {
            read(super::plan::review_views(
                &tx,
                (head, head),
                self.selected(),
                self.before,
            )?)
        })
    }

    pub fn inspect(
        &self,
        home: &Home,
        note: Option<CommitNote<'_>>,
    ) -> Result<CommitPreview, Error> {
        let pass = admit::<RevertCommitOp>(&home.shared.admission)?;
        let tx = self.basis.open(home, &pass)?;
        self.basis.fenced(home, tx, |tx, head| {
            let (plan, _) = self
                .basis
                .resolve_rows(home, &pass, tx, &self.decisions, head)?;
            let plan = plan.finish(note)?;
            let by = (self.basis.reader, self.basis.target.id);
            home.preview_replay(ReplayReview::Revert(&pass), plan.tx, by, plan.node)
        })
    }
}
