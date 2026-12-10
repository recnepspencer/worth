//! Replaying one change onto a branch: cherry-pick, revert, re-applying an
//! undone merge and adopting a gesture. Each is a three-way merge of the
//! change onto the branch head, committed as an ordinary transaction. A
//! replay bound to a principal (`*_as`) names the branch it reads the
//! change from: the lifecycle table's source-read requirement is cleared
//! for the actor first, the commit must be in that branch's history, and
//! the replayed writes are admitted on the target as the actor's own.

use std::sync::Arc;

use worth_authz::Audience;
use worth_id::{BranchId, CommitId, EntityId};

use super::merging::merge_inputs;
use super::publish::Receipt;
use super::Home;
use crate::commit::{Advance, Advancing, Tx};
use crate::git::{CommitKind, CommitNode, Resolutions};
use crate::lifecycle::{
    admit, AdoptGestureOp, CherryPickOp, GatePass, GatedOp, ReapplyMergeOp, RevertCommitOp,
};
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

/// Which replay a commit undergoes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Replayed {
    Pick,
    Revert,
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
            Self::Revert => user(CommitKind::Revert),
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

fn silent(_: &mut Tx) -> Result<(), Error> {
    Ok(())
}

impl Home {
    /// Applies what `commit` changed relative to its first parent onto
    /// `branch`'s head (a revert undoes it instead). Bound to `by`, the
    /// source read is cleared from facts read through the replay's own
    /// transaction — before the commit is even looked up, so an actor who
    /// may not read the source learns nothing of its history — and the
    /// commit is then taken from `by.source`'s history only.
    fn replay<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        (branch, commit): (BranchId, CommitId),
        replayed: Replayed,
        by: Option<ReplayAs>,
        note: CommitNote<'_>,
    ) -> Result<Receipt, Error> {
        let mut tx = self.begin_tx(pass, branch, by.map(|by| by.actor))?;
        let root = Arc::clone(&tx.base);
        let node = match by {
            None => root.commit(commit)?,
            Some(by) => {
                let policy = tx.schema.policy().clone();
                let reader = Audience::new(by.actor, by.source, self.now()?);
                tx.with_facts(|facts| pass.clear_source_read(facts, &policy, reader))??;
                root.branch_commit(by.source, commit)?
            }
        };
        let (advancing, kind) = replayed.advancing(&node)?;
        let parent = *node
            .parents
            .first()
            .ok_or(Error::Schema("the root commit changes nothing"))?;
        let parent = root.commit(parent)?;
        let (before, after) = (&parent.snapshot.rows, &node.snapshot.rows);
        let keys = node.writes.load()?.iter().map(|write| write.key).collect();
        let rows = match replayed {
            Replayed::Revert => (std::slice::from_ref(after), before),
            Replayed::Pick | Replayed::Reapply => (std::slice::from_ref(before), after),
        };
        let (mut tx, conflicts) = self.three_way_on(tx, rows, &keys, &Resolutions::new())?;
        if !conflicts.is_empty() {
            return Err(Error::MergeConflicts {
                conflicts: conflicts.len(),
            });
        }
        (tx.kind, tx.advancing) = (kind, advancing);
        note(&mut tx)?;
        self.commit_checked(pass, tx, |_| Ok(())).into_result()
    }

    pub fn cherry_pick(&self, branch: BranchId, commit: CommitId) -> Result<Receipt, Error> {
        self.cherry_pick_noted(branch, commit, &mut silent)
    }

    /// [`Home::cherry_pick`], with `note` written into its commit.
    pub fn cherry_pick_noted(
        &self,
        branch: BranchId,
        commit: CommitId,
        note: CommitNote<'_>,
    ) -> Result<Receipt, Error> {
        let pass = admit::<CherryPickOp>(&self.shared.admission)?;
        self.replay(&pass, (branch, commit), Replayed::Pick, None, note)
    }

    /// [`Home::cherry_pick`] by `by.actor`, of a commit in `by.source`'s
    /// history: refused unless the actor may read the source and write
    /// every row the pick writes on `branch` (see [`ReplayAs`]).
    pub fn cherry_pick_as(
        &self,
        branch: BranchId,
        commit: CommitId,
        by: ReplayAs,
    ) -> Result<Receipt, Error> {
        let pass = admit::<CherryPickOp>(&self.shared.admission)?;
        self.replay(
            &pass,
            (branch, commit),
            Replayed::Pick,
            Some(by),
            &mut silent,
        )
    }

    pub fn revert_commit(&self, branch: BranchId, commit: CommitId) -> Result<Receipt, Error> {
        self.revert_commit_noted(branch, commit, &mut silent)
    }

    /// [`Home::revert_commit`], with `note` written into its commit.
    pub fn revert_commit_noted(
        &self,
        branch: BranchId,
        commit: CommitId,
        note: CommitNote<'_>,
    ) -> Result<Receipt, Error> {
        let pass = admit::<RevertCommitOp>(&self.shared.admission)?;
        self.replay(&pass, (branch, commit), Replayed::Revert, None, note)
    }

    /// [`Home::revert_commit`] by `by.actor`, of a commit in `by.source`'s
    /// history: refused unless the actor may read the source and write
    /// every row the revert writes on `branch` (see [`ReplayAs`]).
    pub fn revert_commit_as(
        &self,
        branch: BranchId,
        commit: CommitId,
        by: ReplayAs,
    ) -> Result<Receipt, Error> {
        let pass = admit::<RevertCommitOp>(&self.shared.admission)?;
        self.replay(
            &pass,
            (branch, commit),
            Replayed::Revert,
            Some(by),
            &mut silent,
        )
    }

    /// Re-applies a merge that was undone or reverted, as a merge of the
    /// same source again.
    pub fn reapply_undone_merge(
        &self,
        branch: BranchId,
        merge: CommitId,
    ) -> Result<Receipt, Error> {
        let pass = admit::<ReapplyMergeOp>(&self.shared.admission)?;
        let replayed = Replayed::Reapply;
        self.replay(&pass, (branch, merge), replayed, None, &mut silent)
    }

    /// [`Home::reapply_undone_merge`] by `by.actor`, of a merge in
    /// `by.source`'s history — an undone merge stays on its branch's redo
    /// tip: refused unless the actor may read the source and write every
    /// row the merge writes on `branch` (see [`ReplayAs`]).
    pub fn reapply_undone_merge_as(
        &self,
        branch: BranchId,
        merge: CommitId,
        by: ReplayAs,
    ) -> Result<Receipt, Error> {
        let pass = admit::<ReapplyMergeOp>(&self.shared.admission)?;
        let replayed = Replayed::Reapply;
        self.replay(&pass, (branch, merge), replayed, Some(by), &mut silent)
    }

    /// Adopts a gesture: its net change becomes one commit on the branch it
    /// was opened over, and the gesture branch closes in the same delta.
    /// Refused with `HeadMoved` on the gesture when it moved, closed or was
    /// replaced after its head was read, so no gesture commit is lost and
    /// no other gesture closes.
    pub fn adopt_gesture(&self, gesture: BranchId) -> Result<Receipt, Error> {
        self.adopt_gesture_noted(gesture, &mut silent)
    }

    /// [`Home::adopt_gesture`], with `note` written into the adopting
    /// commit.
    pub fn adopt_gesture_noted(
        &self,
        gesture: BranchId,
        note: CommitNote<'_>,
    ) -> Result<Receipt, Error> {
        let pass = admit::<AdoptGestureOp>(&self.shared.admission)?;
        let root = self.root()?;
        let parent = root
            .reference(gesture)?
            .gesture_of
            .ok_or(Error::NotAGesture(gesture))?;
        let (into, from) = (root.reference(parent)?.head, root.reference(gesture)?.head);
        let inputs = merge_inputs(&root, (into, from), &root.graph.merge_bases(into, from)?)?;
        let (mut tx, conflicts) = self.three_way(
            &pass,
            parent,
            (&inputs.bases, &inputs.source),
            &inputs.keys,
            &Resolutions::new(),
        )?;
        if !conflicts.is_empty() {
            return Err(Error::MergeConflicts {
                conflicts: conflicts.len(),
            });
        }
        (tx.kind, tx.advancing) = (
            CommitKind::GestureAdopt,
            Advancing {
                advance: Advance::GestureAdopt,
                merge_source: None,
                adopts: Some((gesture, from)),
            },
        );
        note(&mut tx)?;
        self.commit_checked(&pass, tx, |_| Ok(())).into_result()
    }
}
