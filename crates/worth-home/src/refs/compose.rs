//! Composing ref edits onto a publication delta under the governance fence.
use crate::proposal::Edits;
use crate::{Error, ForkNote, Home};
use std::sync::Arc;
use worth_authz::{Ability, PublicationEdit, RefOrigin};
use worth_id::{BranchId, BranchTransition, CommitId};
use worth_relational::{
    admit, branch_slot, require_branch_right, visible_tag, DbRoot, DeleteBranchOp,
    DurabilityPolicy, ForkGrantCeiling, ForkOp, ReadView, RefOp, RootDelta, SetSharingOp, Sharing,
    TagFrontierOp, Validity,
};

impl Edits {
    /// An up-to-date merge lands on the existing target, without a move.
    pub(crate) fn at_current_head(&mut self) {
        for edit in &mut self.edits {
            if let PublicationEdit::Pin { origin, .. } | PublicationEdit::Tag { origin, .. } = edit
            {
                *origin = RefOrigin::BranchHead;
            }
        }
    }

    pub(crate) fn lanes(&self, mut branches: Vec<BranchId>) -> Vec<BranchId> {
        for edit in &self.edits {
            match edit {
                PublicationEdit::Share { branch, .. } => branches.push(*branch),
                PublicationEdit::CloseMergedSource { source, .. } => branches.push(*source),
                PublicationEdit::Pin { .. } | PublicationEdit::Tag { .. } => {}
            }
        }
        branches
    }

    // The host masks inaccessible branches before planning. Recheck entry
    // against the publication root in case grants changed in the meantime.
    fn enter(
        &self,
        home: &Home,
        root: &DbRoot,
        branch: BranchId,
        limits: &mut Validity,
    ) -> Result<(), Error> {
        let actor = self.reader.on(branch, home.now()?);
        require_branch_right(root, &home.shared.schema, Some(actor), Ability::Enter)?;
        limits.grant(root, actor)
    }

    /// Judge every stated stamp on `root`, which the caller publishes onto
    /// or answers from, so no write lands between the two.
    pub(crate) fn expected_stand(
        &self,
        home: &Home,
        root: &DbRoot,
        target: BranchId,
        limits: &mut Validity,
    ) -> Result<(), Error> {
        if self.expected.is_empty() {
            return Ok(());
        }
        let actor = self.reader.on(target, home.now()?);
        limits.grant(root, actor)?;
        let root = Arc::new(root.clone());
        let view = ReadView::at(home.shared.schema.clone(), root, actor, None)?;
        for &(entity, stamp) in &self.expected {
            if view.stamp(entity)? != stamp {
                return Err(Error::ExpectationFailed { entity });
            }
        }
        Ok(())
    }

    pub(crate) fn compose(
        &self,
        home: &Home,
        root: &DbRoot,
        (target, merged_source): (BranchId, Option<BranchId>),
        limits: &mut Validity,
        delta: &mut RootDelta,
    ) -> Result<(), Error> {
        let RootDelta::Transaction { ops, writes, .. } = delta else {
            return Err(Error::Corrupt("incarnation in ref transaction"));
        };
        limits.effects.extend_from_slice(&self.effects);
        self.enter(home, root, target, limits)?;
        self.expected_stand(home, root, target, limits)?;
        let principal = self.reader.principal();
        let mut next = root.next_branch;
        let mut names = std::collections::BTreeSet::new();
        let mut slots = std::collections::BTreeSet::new();
        let mut policies = std::collections::BTreeSet::new();
        let mut closed = std::collections::BTreeSet::new();
        let mut landed = None;
        for edit in &self.edits {
            match *edit {
                PublicationEdit::Pin {
                    ref name,
                    origin,
                    protection,
                } => {
                    let pass = admit::<ForkOp>(&home.shared.admission)?;
                    pass.clear(target, root.protection(target)?)?;
                    home.require_right(root, (target, Some(principal)), Ability::Fork, limits)?;
                    if let Some((actor, _)) = limits.branch.take() {
                        limits.grant(root, actor)?;
                    }
                    if !names.insert(name) {
                        return Err(Error::NameTaken);
                    }
                    home.admit_protection(protection)?;
                    let branch = BranchId::new(next);
                    next = next
                        .checked_add(1)
                        .ok_or(Error::Corrupt("branch ids exhausted"))?;
                    let rows = crate::noted::opening_rows(
                        root,
                        BranchTransition {
                            from: target,
                            branch,
                        },
                        Some(protection),
                        (ForkNote::Name(name.clone()), false),
                        Vec::new(),
                    )?;
                    writes.extend(rows);
                    ops.push(RefOp::OpenRef {
                        feature: false,
                        branch,
                        from: target,
                        origin,
                        durability: DurabilityPolicy::PowerLossDurable,
                        pinned: true,
                        gesture_of: None,
                        ceiling: ForkGrantCeiling::inherit_all(),
                    });
                }
                PublicationEdit::Tag {
                    slot,
                    expected,
                    origin,
                } => {
                    admit::<TagFrontierOp>(&home.shared.admission)?;
                    home.admit_tag(root, target, self.reader, origin, limits)?;
                    let tag = branch_slot(target, slot);
                    if !slots.insert(slot) {
                        return Err(Error::TagMoved);
                    }
                    let current = visible_tag(root, target, tag)?;
                    let commit = match origin {
                        RefOrigin::BranchHead => root.reference(target)?.head,
                        RefOrigin::LandedCommit => match landed {
                            Some(id) => id,
                            None => *landed.insert(landing(root, ops)?),
                        },
                    };
                    writes.push(crate::tags::tag_write(
                        tag,
                        current,
                        expected,
                        Some(commit),
                    )?);
                }
                PublicationEdit::Share { branch, protection } => {
                    let sharing = protection.map_or(Sharing::Private, Sharing::Shared);
                    admit::<SetSharingOp>(&home.shared.admission)?;
                    if !policies.insert(branch) {
                        return Err(Error::Schema("duplicate sharing update"));
                    }
                    if branch != target {
                        self.enter(home, root, branch, limits)?;
                    }
                    let row = home.sharing_write(root, branch, sharing, Some(principal), limits)?;
                    if let Some((actor, _)) = limits.branch.take() {
                        limits.grant(root, actor)?;
                    }
                    writes.push(row);
                    ops.push(RefOp::SetSharing { branch, sharing });
                }
                PublicationEdit::CloseMergedSource {
                    source,
                    merged_into,
                } => {
                    if merged_into != target || merged_source != Some(source) || source == target {
                        return Err(Error::Schema("close merged source mismatch"));
                    }
                    if !closed.insert(source) {
                        return Err(Error::Schema("duplicate close merged source"));
                    }
                    crate::noted::deletable(root, source)?;
                    let pass = admit::<DeleteBranchOp>(&home.shared.admission)?;
                    pass.clear(source, root.protection(source)?)?;
                    home.require_right(root, (source, Some(principal)), Ability::Delete, limits)?;
                    if let Some((actor, _)) = limits.branch.take() {
                        limits.grant(root, actor)?;
                    }
                    if root.reference(source)?.pinned {
                        return Err(Error::BranchPinned(source));
                    }
                    let mut records = crate::record_edit::Records::new(root);
                    records.discard(source)?;
                    writes.extend(records.settled(Vec::new())?);
                    ops.extend(crate::git::closing(
                        root,
                        source,
                        root.reference(source)?.gesture_of,
                    ));
                }
            }
        }
        if !self.commit_writes.is_empty() {
            let commit = match landed {
                Some(id) => id,
                None => landing(root, ops).unwrap_or(root.reference(target)?.head),
            };
            for hook in &self.commit_writes {
                writes.extend(hook(root, commit)?);
            }
        }
        Ok(())
    }
}

fn landing(root: &DbRoot, ops: &[RefOp]) -> Result<CommitId, Error> {
    match ops.first() {
        Some(RefOp::PublishCommit(commit)) => commit.landed_id(root),
        Some(RefOp::MoveRef {
            movement: worth_relational::Move::FastForward { to, .. },
            ..
        }) => Ok(*to),
        _ => Err(Error::Schema("no landed commit")),
    }
}
