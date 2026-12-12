//! Replaying one change onto a branch: cherry-pick, revert, re-applying an
//! undone merge and adopting a gesture. Each is a three-way merge of the
//! change onto the branch head, committed as an ordinary transaction. A
//! replay bound to a principal (`by: Some(ReplayAs)`) names the branch it
//! reads the change from: the lifecycle table's source-read requirement is
//! cleared for the actor first, the commit must be in that branch's history, and
//! the replayed writes are admitted on the target as the actor's own.

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_authz::{Audience, BranchAuthorization};
use worth_id::{BranchId, CommitId, EntityId};

use super::merge_gate::{touched_rows, Changes};
use super::merge_inputs::merge_inputs;
use super::receipt::Receipt;
use super::Home;
use crate::commit::{Advance, Advancing, Tx};
use crate::git::{CommitKind, CommitNode, Resolutions, SharedCounters};
use crate::lifecycle::{
    admit, AdoptGestureOp, CherryPickOp, CommitOp, GatePass, ReapplyMergeOp, RevertCommitOp,
};
use crate::rows::directory_key;
use crate::Error;

/// Writes an operation adds to the commit it makes, in the same delta: run
/// on the commit's transaction just before it lands, never when the
/// operation makes no commit. Home records written here land, and sync,
/// with the commit.
pub type CommitNote<'a> = &'a mut dyn FnMut(&mut Tx) -> Result<(), Error>;

/// Who replays a change, and the branch it is read from. The actor must be
/// an active principal holding read on `source`, whose history (from its
/// head or its redo tip) must hold the replayed commit; the commit the
/// replay lands is admitted on the target exactly as one of the actor's
/// own transactions would be, so a replay never writes a row the actor
/// could not write directly.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReplayAs {
    pub actor: EntityId,
    pub source: BranchId,
}

mod custody;
pub(super) use custody::custody_admits;

/// Which replay a commit undergoes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Replayed {
    Pick,
    Revert,
    UndoMerge(crate::Reader),
    Reapply,
}

impl Replayed {
    /// How the replay's commit advances its branch, and its kind. A
    /// re-applied merge is a merge of `node`'s source (second parent) again.
    fn advancing(self, node: &CommitNode) -> Result<(Advancing, CommitKind), Error> {
        let user = |kind| {
            let advancing = Advancing {
                advance: Advance::UserCommit,
                merge_source: None,
                adopts: None,
            };
            Ok((advancing, kind))
        };
        match self {
            Self::Pick => user(CommitKind::CherryPick),
            Self::Revert | Self::UndoMerge(_) => user(CommitKind::Revert),
            Self::Reapply => {
                let source = *node
                    .parents
                    .get(1)
                    .ok_or(Error::Schema("not a merge commit"))?;
                let advancing = Advancing {
                    advance: Advance::Merge,
                    merge_source: Some(source),
                    adopts: None,
                };
                Ok((advancing, CommitKind::Merge))
            }
        }
    }
}

impl Home {
    /// Applies what `commit` changed relative to its first parent onto
    /// `branch`'s head (a revert undoes it instead). Bound to `by`, the
    /// source read is cleared from facts read through the replay's own
    /// transaction — before the commit is even looked up, so an actor who
    /// may not read the source learns nothing of its history — and the
    /// commit is then taken from `by.source`'s history only.
    fn replay<Op: CommitOp>(
        &self,
        pass: &GatePass<Op>,
        (branch, commit): (BranchId, CommitId),
        replayed: Replayed,
        by: Option<ReplayAs>,
        note: Option<CommitNote<'_>>,
    ) -> Result<Receipt, Error> {
        let mut tx = self.begin_tx(pass, branch, by.map(|by| by.actor))?;
        let root = Arc::clone(&tx.base);
        let node = match by {
            None => root.commit(commit)?,
            Some(by) => {
                let policy = tx.schema.policy().clone();
                let reader = Audience::new(by.actor, by.source, self.now()?);
                tx.with_facts(|facts| pass.clear_source_read(facts, &policy, reader))??;
                if root.reference(by.source)?.rollback.is_some() {
                    return Err(Error::MergePlanChanged);
                }
                root.branch_commit(by.source, commit)?
            }
        };
        let rollback = match replayed {
            Replayed::UndoMerge(reader) => {
                let undo = tx.reference.rollback.ok_or(Error::MergePlanChanged)?;
                if by.is_none_or(|by| by.source != undo.target)
                    || undo.merged != commit
                    || undo.state != crate::git::RollbackState::Incomplete
                    || reader.principal() != undo.author
                    || reader.purpose() != undo.purpose
                {
                    return Err(Error::MergePlanChanged);
                }
                undo.check_base(root.reference(undo.target)?)?;
                Some((undo, reader))
            }
            _ if tx.reference.rollback.is_some() => return Err(Error::MergePlanChanged),
            Replayed::Pick | Replayed::Revert | Replayed::Reapply => None,
        };
        let reverting = matches!(replayed, Replayed::Revert | Replayed::UndoMerge(_));
        custody_admits(&root, &node, reverting)?;
        let (advancing, kind) = replayed.advancing(&node)?;
        let parent = *node
            .parents
            .first()
            .ok_or(Error::Schema("the root commit changes nothing"))?;
        let parent = root.commit(parent)?;
        let (before, after) = (&parent.snapshot.rows, &node.snapshot.rows);
        let mut keys = node.authored_keys(&tx.schema)?;
        let shared = SharedCounters::replay(
            &root.graph,
            tx.reference.head,
            &node,
            kind,
            &tx.schema,
            &mut keys,
        )?;
        if let Some(by) = by {
            // The replay carries the commit's rows out of the source: the
            // actor must read every one of them there, as a merge would.
            let sides = if reverting {
                [after, before]
            } else {
                [before, after]
            };
            let judged = Changes::between(sides).authority_keys(&tx.schema, &keys)?;
            let rows = touched_rows(&judged, sides)?;
            let reader = Audience::new(by.actor, by.source, self.now()?);
            read_source(&mut tx, reader, &root.head(by.source)?.snapshot.rows, &rows)?;
            if tx.schema.has_floors() {
                for side in [before, after] {
                    read_protected(&mut tx, reader, side, &judged)?;
                }
            }
        }
        let rows = match replayed {
            Replayed::Revert | Replayed::UndoMerge(_) => (std::slice::from_ref(after), before),
            Replayed::Pick | Replayed::Reapply => (std::slice::from_ref(before), after),
        };
        // The replay's own clock (a re-applied merge's Lamport clock
        // included) stamps every row it writes, the merged ones too.
        (tx.kind, tx.advancing) = (kind, advancing);
        let (mut tx, conflicts) = self.three_way_on(
            tx,
            rows,
            &keys,
            (&Resolutions::new(), &BTreeSet::new()),
            shared,
            super::merge_inputs::Planning::Compute,
        )?;
        if !conflicts.is_empty() {
            if let Some((undo, reader)) = rollback {
                keys.extend(tx.rows.written());
                keys.extend(conflicts.iter().map(|conflict| conflict.key));
                self.admit_rollback_conflicts(&mut tx, undo, reader, &keys)?;
            }
            return Err(Error::MergeConflicts {
                conflicts: conflicts.len(),
            });
        }
        if rollback.is_some() {
            Self::require_whole_revert(&mut tx, &keys, [before, after])?;
        }
        // Whoever authored the replayed commit stands behind this one too.
        tx.governed.replayed_from = Some(node.id);
        if let Some(note) = note {
            note(&mut tx)?;
        }
        // Custody again on the root the commit lands on: an effect claimed
        // since the replay began is sent, and its commit no longer rewinds.
        let protected = tx.schema.has_floors();
        let home = self.clone();
        self.commit_checked(pass, tx, move |now| {
            if let Some(by) = by
                && protected
                && root.reference(by.source)?.head != now.reference(by.source)?.head
            {
                return Err(Error::HeadMoved { branch: by.source });
            }
            if let Some((undo, reader)) = rollback {
                undo.check_base(now.reference(undo.target)?)?;
                home.require_history(now, undo.target, reader)?;
            }
            custody_admits(now, &node, reverting)
        })
        .into_result()
    }

    /// Applies what `commit` changed relative to its first parent onto
    /// `branch`'s head, with `note`, when given, written into the picking
    /// commit. Bound to a principal by `by`, it is refused unless the actor
    /// may read `by.source`, whose history holds `commit`, and write every
    /// row the pick writes on `branch` (see [`ReplayAs`]); with `None` it
    /// is trusted.
    pub fn cherry_pick(
        &self,
        branch: BranchId,
        commit: CommitId,
        by: Option<ReplayAs>,
        note: Option<CommitNote<'_>>,
    ) -> Result<Receipt, Error> {
        let pass = admit::<CherryPickOp>(&self.shared.admission)?;
        self.replay(&pass, (branch, commit), Replayed::Pick, by, note)
    }

    /// Undoes what `commit` changed relative to its first parent, as a new
    /// commit on `branch`'s head, with `note`, when given, written into the
    /// reverting commit; bound to a principal by `by` exactly as
    /// [`Home::cherry_pick`] is. Refused with
    /// [`Error::ExternalEffectCannotRewind`] when `commit` emitted an effect
    /// that may have been sent: what was sent is answered forward.
    pub fn revert_commit(
        &self,
        branch: BranchId,
        commit: CommitId,
        by: Option<ReplayAs>,
        note: Option<CommitNote<'_>>,
    ) -> Result<Receipt, Error> {
        let pass = admit::<RevertCommitOp>(&self.shared.admission)?;
        self.replay(&pass, (branch, commit), Replayed::Revert, by, note)
    }

    /// Complete a registered rollback fork through the ordinary revert.
    pub(super) fn revert_proposal(
        &self,
        proposal: BranchId,
        target: BranchId,
        merged: CommitId,
        reader: crate::Reader,
    ) -> Result<Receipt, Error> {
        let pass = admit::<RevertCommitOp>(&self.shared.admission)?;
        let by = ReplayAs {
            actor: reader.principal(),
            source: target,
        };
        let receipt = self.replay(
            &pass,
            (proposal, merged),
            Replayed::UndoMerge(reader),
            Some(by),
            None,
        )?;
        if receipt.commit().is_none() {
            return Err(Error::MergePlanChanged);
        }
        Ok(receipt)
    }

    /// Re-applies a merge that was undone or reverted, as a merge of the
    /// same source again, with `note`, when given, written into its commit;
    /// bound to a principal by `by` exactly as [`Home::cherry_pick`] is. An
    /// undone merge stays on its branch's redo tip, so `by.source`'s
    /// history holds it there.
    pub fn reapply_undone_merge(
        &self,
        branch: BranchId,
        merge: CommitId,
        by: Option<ReplayAs>,
        note: Option<CommitNote<'_>>,
    ) -> Result<Receipt, Error> {
        let pass = admit::<ReapplyMergeOp>(&self.shared.admission)?;
        self.replay(&pass, (branch, merge), Replayed::Reapply, by, note)
    }

    /// Adopts a gesture: its net change becomes one commit on the branch it
    /// was opened over, and the gesture branch closes in the same delta.
    /// Refused with `HeadMoved` on the gesture when it moved, closed or was
    /// replaced after its head was read, so no gesture commit is lost and
    /// no other gesture closes. `note`, when given, is written into the
    /// adopting commit. Bound to a principal by `by`, the adopting commit
    /// is admitted as that principal's own direct write on the parent.
    pub fn adopt_gesture(
        &self,
        gesture: BranchId,
        by: Option<EntityId>,
        note: Option<CommitNote<'_>>,
    ) -> Result<Receipt, Error> {
        let pass = admit::<AdoptGestureOp>(&self.shared.admission)?;
        let root = self.root()?;
        let parent = root
            .reference(gesture)?
            .gesture_of
            .ok_or(Error::NotAGesture(gesture))?;
        let (into, from) = (root.reference(parent)?.head, root.reference(gesture)?.head);
        let inputs = merge_inputs(&root, (into, from), &root.graph.merge_bases(into, from)?)?;
        let mut tx = self.begin_tx(&pass, parent, by)?;
        if let Some(actor) = by
            && tx.schema.has_floors()
        {
            let judged =
                Changes::merging(&inputs, None).authority_keys(&tx.schema, &inputs.source_keys)?;
            read_protected(
                &mut tx,
                Audience::new(actor, gesture, self.now()?),
                &inputs.source,
                &judged,
            )?;
        }
        (tx.kind, tx.advancing) = (
            CommitKind::GestureAdopt,
            Advancing {
                advance: Advance::GestureAdopt,
                merge_source: None,
                adopts: Some((gesture, from)),
            },
        );
        let unjudged = BTreeSet::new();
        let decided = (&Resolutions::new(), &unjudged);
        let (mut tx, conflicts) =
            self.merge_on(tx, &inputs, decided, super::merge_inputs::Planning::Compute)?;
        if !conflicts.is_empty() {
            return Err(Error::MergeConflicts {
                conflicts: conflicts.len(),
            });
        }
        if let Some(note) = note {
            note(&mut tx)?;
        }
        self.commit_checked(&pass, tx, |_| Ok(())).into_result()
    }
}

// An inherited grant reaches the child only on the side where the child
// and its owner edge exist. The target's own edits pass floor admission.
fn read_protected(
    tx: &mut Tx,
    reader: Audience,
    side: &crate::rows::RowSpace,
    keys: &BTreeSet<crate::rows::RowKey>,
) -> Result<(), Error> {
    // Retired names retain their last holder even after its owner edge is gone.
    let mut rows = Vec::new();
    for row in touched_rows(keys, [side])? {
        if tx.schema.protects_group(row.entity().table())
            && side.get(&directory_key(row.entity()))?.is_some()
        {
            rows.push(row);
        }
    }
    if !rows.is_empty() {
        read_source(tx, reader, side, &rows)?;
    }
    Ok(())
}

fn read_source(
    tx: &mut Tx,
    reader: Audience,
    source: &crate::rows::RowSpace,
    rows: &[worth_authz::RowRef],
) -> Result<(), Error> {
    if tx.schema.has_floors() {
        tx.fence_group_access(reader)?;
    }
    let policy = tx.schema.policy().clone();
    tx.with_facts(|facts| {
        let at_source = facts.with_branch(source);
        let read =
            BranchAuthorization::all_from(policy).authorize_source_read(&at_source, reader, rows);
        at_source.settle().map(|()| read)
    })???;
    Ok(())
}
