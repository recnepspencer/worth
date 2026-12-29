//! An undo that keeps the future it leaves. The line holding that future
//! opens in the undo's own delta, so a peer never sees a line whose undo
//! did not land, and none is ever taken back.

use worth_id::{BranchId, CommitId};

use super::noted::ForkNote;
use super::publish::Receipt;
use super::record_edit::Records;
use super::Home;
use crate::Error;
use worth_relational::RefOp;
use worth_relational::{admit, UndoOp};
use worth_relational::{DbRoot, Move, RootDelta};

/// The oldest recorded line forked from `branch` at `landing` that still
/// stands at `branch`'s head.
fn kept(root: &DbRoot, branch: BranchId, landing: CommitId) -> Result<Option<BranchId>, Error> {
    let head = root.reference(branch)?.head;
    for line in Records::new(root).lines()? {
        if line.parent() == branch
            && line.forked_at() == landing
            && (root.branches.get(&line.line())).is_some_and(|held| held.head == head)
        {
            return Ok(Some(line.line()));
        }
    }
    Ok(None)
}

impl Home {
    /// Rewinds `branch` exactly as [`Home::undo`] does, keeping the future
    /// it leaves: the line answered holds the head the undo rewound, opened
    /// in the same delta unless one already held it. `None` when the
    /// branch was rewound before, so its redo tip and the line kept then
    /// still hold that future. The line is one of the branch's own history,
    /// as [`ForkProtection::HistoryLine`](super::ForkProtection) describes.
    pub fn undo_keeping(
        &self,
        from: &worth_relational::ExpectedHeadToken,
        by: Option<worth_relational::Reader>,
    ) -> Result<(Receipt, Option<BranchId>), Error> {
        let pass = admit::<UndoOp>(&self.shared.admission)?;
        // Only a line whose lane this holds may stand in for a new one.
        let branch = from.branch();
        let root = self.root()?;
        // This read only plans lanes. Even an empty history must reach
        // the decision so a stale token wins over NothingToUndo.
        let held = match super::git::undo_span(&root, branch) {
            Ok((_, landing)) => kept(&root, branch, landing)?,
            Err(Error::NothingToUndo) => None,
            Err(error) => return Err(error),
        };
        let lanes: Vec<_> = [branch].into_iter().chain(held).collect();
        let mut line = None;
        let receipt = self.moved(&pass, &lanes, |root, limits| {
            let (to, mut home) = self.undone(root, (from, by), limits)?;
            let mut ops = vec![RefOp::MoveRef {
                branch,
                movement: Move::Undo { to },
            }];
            line = None;
            if root.reference(branch)?.redo_tip.is_none() {
                line = kept(root, branch, to)?.filter(|line| Some(*line) == held);
                if line.is_none() {
                    let id = BranchId::new(root.next_branch);
                    let note = ForkNote::HistoryLine {
                        parent: branch,
                        forked_at: Some(to),
                    };
                    home = super::noted::history_rows(
                        root,
                        worth_id::BranchTransition {
                            from: branch,
                            branch: id,
                        },
                        note,
                        home,
                    )?;
                    line = Some(id);
                    ops.push(RefOp::OpenRef {
                        feature: false,
                        branch: id,
                        from: branch,
                        origin: worth_authz::RefOrigin::BranchHead,
                        durability: root.reference(branch)?.durability,
                        pinned: false,
                        gesture_of: None,
                        ceiling: worth_relational::ForkGrantCeiling::inherit_all(),
                    });
                }
            }
            Ok(RootDelta::transaction(ops, home))
        })?;
        Ok((receipt, line))
    }
}
