//! Replaying one change onto a branch: cherry-pick, revert, re-applying an
//! undone merge and adopting a gesture. Each is a three-way merge of the
//! change onto the branch head, committed as an ordinary transaction.

use worth_id::{BranchId, CommitId};

use super::merging::merge_inputs;
use super::publish::Receipt;
use super::Home;
use crate::commit::{Advance, Advancing, Tx};
use crate::git::{CommitKind, Resolutions};
use crate::lifecycle::{
    admit, AdoptGestureOp, CherryPickOp, GatePass, GatedOp, ReapplyMergeOp, RevertCommitOp,
};
use crate::Error;

/// Writes an operation adds to the commit it makes, in the same delta: run
/// on the commit's transaction just before it lands, never when the
/// operation makes no commit. Home records written here land, and sync,
/// with the commit.
pub type CommitNote<'a> = &'a mut dyn FnMut(&mut Tx) -> Result<(), Error>;

fn silent(_: &mut Tx) -> Result<(), Error> {
    Ok(())
}

impl Home {
    /// Applies what `commit` changed relative to its first parent onto
    /// `branch`'s head (`reverse`: undoes it instead).
    fn replay<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        branch: BranchId,
        commit: CommitId,
        reverse: bool,
        (advancing, kind): (Advancing, CommitKind),
        note: CommitNote<'_>,
    ) -> Result<Receipt, Error> {
        let root = self.root()?;
        let node = root.commit(commit)?;
        let parent = *node
            .parents
            .first()
            .ok_or(Error::Schema("the root commit changes nothing"))?;
        let parent = root.commit(parent)?;
        let (before, after) = (&parent.snapshot.rows, &node.snapshot.rows);
        let keys = node.writes.load()?.iter().map(|write| write.key).collect();
        let rows = if reverse {
            (std::slice::from_ref(after), before)
        } else {
            (std::slice::from_ref(before), after)
        };
        let (mut tx, conflicts) = self.three_way(pass, branch, rows, &keys, &Resolutions::new())?;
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
        let advancing = Advancing {
            advance: Advance::UserCommit,
            merge_source: None,
            adopts: None,
        };
        self.replay(
            &pass,
            branch,
            commit,
            false,
            (advancing, CommitKind::CherryPick),
            note,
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
        let advancing = Advancing {
            advance: Advance::UserCommit,
            merge_source: None,
            adopts: None,
        };
        let kind = (advancing, CommitKind::Revert);
        self.replay(&pass, branch, commit, true, kind, note)
    }

    /// Re-applies a merge that was undone or reverted, as a merge of the
    /// same source again.
    pub fn reapply_undone_merge(
        &self,
        branch: BranchId,
        merge: CommitId,
    ) -> Result<Receipt, Error> {
        let pass = admit::<ReapplyMergeOp>(&self.shared.admission)?;
        let source = *self
            .root()?
            .commit(merge)?
            .parents
            .get(1)
            .ok_or(Error::Schema("not a merge commit"))?;
        let advancing = Advancing {
            advance: Advance::Merge,
            merge_source: Some(source),
            adopts: None,
        };
        self.replay(
            &pass,
            branch,
            merge,
            false,
            (advancing, CommitKind::Merge),
            &mut silent,
        )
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
