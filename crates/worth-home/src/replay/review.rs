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
    pick: Option<(BranchRef, AuthorityPosture, BranchProtection)>,
}

struct Decision {
    rows: Vec<MergeConflict>,
    side: Side,
}

/// A disclosed selection and its remaining disputes. No branch or durable
/// review is created. Every decision refers to an issued conflict.
pub struct ReplayPlan {
    basis: Arc<Basis>,
    before: CommitId,
    decisions: Vec<Arc<Decision>>,
    conflicts: Vec<MergeConflict>,
    digest: ApprovalDigest,
}

impl Home {
    /// Bind the selected first-parent delta and both branch references.
    pub fn review_cherry_pick(
        &self,
        target: BranchId,
        selected: CommitId,
        by: ReplayAs,
    ) -> Result<ReplayPlan, Error> {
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
        let basis = Arc::new(Basis {
            home: Arc::downgrade(&self.shared),
            target: tx.opening_ref(),
            protection: tx.protection(target)?,
            posture: head.posture()?,
            reader: by.actor,
            selected,
            pick: Some((
                *tx.opening_root().reference(by.source)?,
                source.posture()?,
                tx.protection(by.source)?,
            )),
        });
        basis.issue(self, &pass, tx, Vec::new())
    }

    pub fn review_revert(
        &self,
        branch: BranchId,
        selected: CommitId,
        reader: Reader,
    ) -> Result<ReplayPlan, Error> {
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
            pick: None,
        });
        basis.issue(self, &pass, tx, Vec::new())
    }
}

impl Basis {
    fn open<Op: worth_relational::CommitOp>(
        &self,
        home: &Home,
        pass: &GatePass<Op>,
    ) -> Result<Tx, Error> {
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
        run: impl FnOnce(Tx, &ReadView, &ReadView) -> Result<T, E>,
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
        if let Some((reference, posture, protection)) = &self.pick {
            if tx.protection(reference.id)? != *protection {
                return Err(Error::ReleaseUnavailable.into());
            }
            let source = view.answer_on(reference.id)?;
            if tx.opening_root().reference(reference.id)? != reference
                || &source.posture()? != posture
            {
                return Err(Error::MergePlanChanged.into());
            }
            if !source.has_unrestricted_read_disclosure(true)? {
                return Err(Error::UnknownCommit(self.selected).into());
            }
            tx.fence_group_access(source.audience())?;
            home.release_after(crate::ReleaseFence::Review(&[&view, &source]), None, || {
                run(tx, &view, &source)
            })
        } else {
            home.release_after(crate::ReleaseFence::Review(&[&view]), None, || {
                run(tx, &view, &view)
            })
        }
    }

    fn resolve_rows<Op: worth_relational::CommitOp>(
        &self,
        home: &Home,
        pass: &GatePass<Op>,
        mut tx: Tx,
        decisions: &[Arc<Decision>],
        (head, from): (&ReadView, &ReadView),
    ) -> Result<(Plan, Resolutions), Error> {
        let mut choices = Resolutions::new();
        let actor = self.reader.principal();
        let source = self.pick.as_ref().map_or(self.target.id, |(r, ..)| r.id);
        if !decisions.is_empty() {
            tx.require_branch_ability((actor, home.now()?), self.target.id, Ability::Commit)?;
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
            (
                self.selected,
                if self.pick.is_some() {
                    Replayed::Pick
                } else {
                    Replayed::Revert
                },
            ),
            Some(ReplayAs {
                actor: self.reader,
                source,
            }),
            &choices,
            Some((head, from)),
        );
        let plan = match result {
            Err(Error::Authz(_)) => return Err(Error::UnknownCommit(self.selected)),
            other => other?,
        };
        if source != self.target.id {
            from.branch_protection()?
                .require(BranchOperation::MergeAsSource, source)?;
        }
        if plan
            .conflicts
            .iter()
            .any(|c| choices.choice(&c.row_key()).is_some())
        {
            return Err(Error::MergePlanChanged);
        }
        Ok((plan, choices))
    }

    fn issue<Op: worth_relational::CommitOp>(
        self: &Arc<Self>,
        home: &Home,
        pass: &GatePass<Op>,
        tx: Tx,
        decisions: Vec<Arc<Decision>>,
    ) -> Result<ReplayPlan, Error> {
        self.fenced(home, tx, |tx, head, from| {
            let (plan, choices) = self.resolve_rows(home, pass, tx, &decisions, (head, from))?;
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
                let (without, _) = self.resolve_rows(home, pass, tx, &others, (head, from))?;
                if !prior.rows.iter().all(|r| without.conflicts.contains(r)) {
                    return Err(Error::MergePlanChanged);
                }
            }
            let target = self.target;
            let id = home.home_id();
            let ordered = choices
                .plan(id, target.head, plan.before, &[self.selected])?
                .resolutions_digest();
            let prefix = Derivation::new(Domain::MergePlan);
            let prefix = if let Some((source, ..)) = &self.pick {
                prefix
                    .framed(b"reviewed-pick/v1")
                    .u64(source.id.get())
                    .fixed(&source.head.to_bytes())
                    .u64(source.movement_generation)
                    .u64(u64::from(source.is_speculative()))
            } else {
                prefix.framed(b"reviewed-revert/v1")
            };
            let digest = prefix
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
            Ok(ReplayPlan {
                basis: self.clone(),
                before: plan.before,
                decisions,
                conflicts: plan.conflicts,
                digest: ApprovalDigest::from_bytes(digest),
            })
        })
    }
}

impl ReplayPlan {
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
        if self.basis.pick.is_some() {
            let pass = admit::<CherryPickOp>(&home.shared.admission)?;
            self.basis
                .issue(home, &pass, self.basis.open(home, &pass)?, decisions)
        } else {
            let pass = admit::<RevertCommitOp>(&home.shared.admission)?;
            self.basis
                .issue(home, &pass, self.basis.open(home, &pass)?, decisions)
        }
    }

    /// One root and one purpose for all three historical projections.
    pub fn with_sides<T, E: From<Error>>(
        &self,
        home: &Home,
        read: impl FnOnce([ReadView; 3]) -> Result<T, E>,
    ) -> Result<T, E> {
        let tx = if self.basis.pick.is_some() {
            self.basis
                .open(home, &admit::<CherryPickOp>(&home.shared.admission)?)?
        } else {
            self.basis
                .open(home, &admit::<RevertCommitOp>(&home.shared.admission)?)?
        };
        self.basis.fenced(home, tx, |tx, head, from| {
            read(super::plan::review_views(
                &tx,
                (head, from),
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
        if let Some((source, ..)) = &self.basis.pick {
            let pass = admit::<CherryPickOp>(&home.shared.admission)?;
            self.preview(
                home,
                &pass,
                ReplayReview::CherryPick(&pass),
                source.id,
                note,
            )
        } else {
            let pass = admit::<RevertCommitOp>(&home.shared.admission)?;
            self.preview(
                home,
                &pass,
                ReplayReview::Revert(&pass),
                self.basis.target.id,
                note,
            )
        }
    }
    fn preview<Op: worth_relational::CommitOp>(
        &self,
        home: &Home,
        pass: &GatePass<Op>,
        review: ReplayReview<'_>,
        source: BranchId,
        note: Option<CommitNote<'_>>,
    ) -> Result<CommitPreview, Error> {
        let tx = self.basis.open(home, pass)?;
        self.basis.fenced(home, tx, |tx, head, from| {
            let (plan, _) =
                self.basis
                    .resolve_rows(home, pass, tx, &self.decisions, (head, from))?;
            let plan = plan.finish(note)?;
            home.preview_replay(review, plan.tx, (self.basis.reader, source), plan.node)
        })
    }
}
