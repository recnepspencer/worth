//! Admission, review binding and recovery of a precise mainline rollback.
use super::{Home, MergeOptions, Receipt};
use crate::commit::DbRoot;
use crate::git::{CommitKind, Rollback, RollbackState};
use crate::view::{require_branch_right, ReadView, Reader};
use crate::Error;
use worth_authz::Ability;
use worth_id::{BranchId, CommitId};

impl Home {
    /// Finish the attributed revert or release the incomplete fork together
    /// with its name. A crash can leave an inert fork for an owner to discard.
    pub fn prepare_revert<E: From<Error>>(
        &self,
        proposal: BranchId,
        target: BranchId,
        merged: CommitId,
        reader: Reader,
        forget: impl FnOnce(&mut super::record_edit::RecordEdit<'_>) -> Result<(), E>,
    ) -> Result<Receipt, E> {
        let undo = self
            .root()?
            .reference(proposal)?
            .rollback
            .ok_or(Error::MergePlanChanged)?;
        if undo.author != reader.principal()
            || undo.purpose != reader.purpose()
            || undo.merged != merged
            || undo.target != target
            || undo.state != RollbackState::Incomplete
        {
            return Err(Error::MergePlanChanged.into());
        }
        self.revert_proposal(proposal, target, merged, reader)
            .map_err(|error| {
                // The revert's own refusal, or its unknown outcome, is the
                // answer. Cleanup can fail in turn: the revert may have
                // landed, or the disk may be gone. What is left then is an
                // unlandable fork that a holder of Delete can discard.
                let _released = self.delete_with(proposal, Some(undo.author), Some(undo), forget);
                error.into()
            })
    }

    /// A merge law can find that the target already holds part of the
    /// reversal, as when an increment was withdrawn before and edited back.
    /// Nothing may land unless every change of the merge is undone.
    pub(super) fn require_whole_revert(
        tx: &mut crate::commit::Tx,
        keys: &std::collections::BTreeSet<crate::rows::RowKey>,
        [before, after]: [&crate::rows::RowSpace; 2],
    ) -> Result<(), Error> {
        for key in keys {
            let restored = before.get(key)?;
            let cell = restored.as_ref().map(|row| row.cell());
            if cell != after.get(key)?.as_ref().map(|row| row.cell())
                && cell != tx.rows.get(key)?.as_ref()
            {
                return Err(Error::MergePlanChanged);
            }
        }
        Ok(())
    }

    /// A dependent edge or placement can conflict without appearing in
    /// the original merge. Require disclosure on both snapshots and the
    /// ordinary merge gate for the entire affected set before counting.
    pub(super) fn admit_rollback_conflicts(
        &self,
        tx: &mut crate::commit::Tx,
        undo: Rollback,
        reader: Reader,
        keys: &std::collections::BTreeSet<crate::rows::RowKey>,
    ) -> Result<(), Error> {
        let root = tx.base.clone();
        let actor = reader.on(undo.target, self.now()?);
        let view = |id| ReadView::at(tx.schema.clone(), root.clone(), actor, Some(id));
        let parent = view(undo.parent)?;
        let current = view(undo.base)?;
        for key in keys {
            if !super::merge_review::visible([&current, &parent], key)? {
                return Err(Error::MergePlanChanged);
            }
        }
        let writes =
            super::merge_gate::Writes::merging(&tx.schema, keys, [current.rows(), parent.rows()])?;
        let target = tx.reference;
        let source = root.reference(undo.target)?;
        self.admit_conflict_writes(
            tx,
            (&target, source),
            current.rows(),
            writes,
            Some(undo.author),
        )
    }

    /// Land only the named rollback, with a mandatory reviewed plan.
    pub fn undo_merge(
        &self,
        pair: (BranchId, BranchId),
        merged: CommitId,
        reader: Reader,
        choices: &crate::Resolutions,
        expected: worth_merge::MergePlanDigest,
    ) -> Result<Receipt, Error> {
        if !choices.keeps_source() {
            return Err(Error::MergePlanChanged);
        }
        let options = MergeOptions {
            actor: Some(reader.principal()),
            expected: Some(expected),
            resolutions: choices.clone(),
            approver: None,
        };
        self.land_merge(pair.0, pair.1, &options, Some((merged, reader)), None)
    }

    pub(super) fn require_history(
        &self,
        root: &DbRoot,
        target: BranchId,
        reader: Reader,
    ) -> Result<(), Error> {
        let actor = reader.on(target, self.now()?);
        for ability in [Ability::Enter, Ability::Read] {
            require_branch_right(root, &self.shared.schema, Some(actor), ability)?;
        }
        Ok(())
    }

    /// Walk and disclose outside the writer. Fork admission fences the
    /// captured target and rechecks rights and custody on its publication root.
    pub(super) fn rollback_for(
        &self,
        target: BranchId,
        reader: Reader,
        merged: CommitId,
    ) -> Result<Rollback, Error> {
        let root = self.root()?;
        self.require_history(&root, target, reader)?;
        let actor = reader.on(target, self.now()?);
        let schema = &self.shared.schema;
        require_branch_right(&root, schema, Some(actor), Ability::Fork)?;
        let reference = root.reference(target)?;
        let node = root.graph.on_mainline(reference.head, merged)?;
        let [parent, _] = node.parents.as_slice() else {
            return Err(Error::UnknownCommit(merged));
        };
        if node.kind != CommitKind::Merge {
            return Err(Error::UnknownCommit(merged));
        }
        let view = |id| ReadView::at(schema.clone(), root.clone(), actor, Some(id));
        let before = view(*parent)?;
        let after = view(merged)?;
        let current = &root.head(target)?.snapshot.rows;
        let mut changed = false;
        let mut conflict = false;
        for key in &node.authored_keys(schema)? {
            let old = before.rows().get(key)?;
            let new = after.rows().get(key)?;
            if old.as_ref().map(|r| r.cell()) == new.as_ref().map(|r| r.cell()) {
                continue;
            }
            if !super::merge_review::visible([&before, &after], key)? {
                return Err(Error::UnknownCommit(merged));
            }
            changed = true;
            conflict |= !crate::git::unchanged(schema, key, &new, &current.get(key)?);
        }
        super::replay::custody_admits(&root, &node, true)?;
        if !changed || conflict {
            return Err(Error::MergePlanChanged);
        }
        Ok(Rollback {
            merged,
            parent: *parent,
            target,
            base: reference.head,
            generation: reference.movement_generation,
            author: reader.principal(),
            purpose: reader.purpose(),
            state: RollbackState::Incomplete,
        })
    }

    pub(super) fn check_landing(
        &self,
        root: &DbRoot,
        (target, source): (BranchId, BranchId),
        rollback: Option<(CommitId, Reader)>,
        options: &MergeOptions,
    ) -> Result<Option<Receipt>, Error> {
        if let Some((_, reader)) = rollback {
            self.require_history(root, target, reader)?;
            require_branch_right(
                root,
                &self.shared.schema,
                Some(reader.on(source, self.now()?)),
                Ability::Enter,
            )?;
        }
        let proposal = root.reference(source)?;
        match (proposal.rollback, rollback) {
            (None, None) => Ok(None),
            (Some(undo), Some((merged, _))) if undo.merged == merged && undo.target == target => {
                let RollbackState::Consumed(landed, digest) = undo.state else {
                    self.fence_rollback(root, (target, source), rollback)?;
                    return Ok(None);
                };
                // A lost reply is a read of the original landing. Never
                // recalculate a new plan against the current target.
                if options.expected != Some(digest)
                    || undo.digest(root.home, proposal, &options.resolutions)? != digest
                {
                    return Err(Error::MergePlanChanged);
                }
                root.graph
                    .on_mainline(root.reference(target)?.head, landed)?;
                Ok(Some(Receipt::at_head(target, landed)))
            }
            _ => Err(Error::MergePlanChanged),
        }
    }

    pub(super) fn fence_rollback(
        &self,
        root: &DbRoot,
        (target, source): (BranchId, BranchId),
        rollback: Option<(CommitId, Reader)>,
    ) -> Result<(), Error> {
        let Some((merged, reader)) = rollback else {
            return Ok(());
        };
        self.require_history(root, target, reader)?;
        let proposal = root.reference(source)?;
        let undo = proposal.rollback.ok_or(Error::MergePlanChanged)?;
        undo.ready(root.reference(target)?, proposal)?;
        if undo.merged != merged {
            return Err(Error::MergePlanChanged);
        }
        super::replay::custody_admits(root, root.commit(merged)?.as_ref(), true)
    }
}

impl DbRoot {
    /// Review drafts, preview, approval and publication must all name the
    /// same plan. Reuse the bases already walked for this pair.
    pub(super) fn plan_digest(
        &self,
        (target, source): (BranchId, BranchId),
        bases: &[CommitId],
        choices: &crate::Resolutions,
    ) -> Result<worth_merge::MergePlanDigest, Error> {
        let target = self.reference(target)?;
        let proposal = self.reference(source)?;
        if let Some(undo) = proposal.rollback {
            undo.ready(target, proposal)?;
            undo.digest(self.home, proposal, choices)
        } else {
            Ok(choices
                .plan(self.home, target.head, proposal.head, bases)?
                .digest())
        }
    }
}
