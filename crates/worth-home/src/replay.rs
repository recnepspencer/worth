//! Cherry-pick, revert, merge replay and gesture adoption land through
//! a three-way merge, with source read and target write admission.
use std::collections::BTreeSet;
mod plan;
mod review;
pub use review::ReplayPlan;

use worth_id::{BranchId, CommitId};
use worth_merge::{check_effect_rewind, CustodyVerdict};

use super::merge_inputs::merge_inputs;
use super::merge_touches::Changes;
use super::publish::Receipt;
use super::source_read::{read_protected, read_source};
use super::Home;
use crate::Error;
use worth_relational::{
    admit, AdoptGestureOp, CherryPickOp, CommitOp, GatePass, ReapplyMergeOp, RevertCommitOp,
};
use worth_relational::{
    decode_effect, effect_key, Advance, Advancing, CommitKind, CommitNode, DbRoot, MergeSeal,
    Reader, Resolutions, Tx,
};

/// Additional writes in the same commit, only when the operation appends.
pub type CommitNote<'a> = &'a mut dyn FnMut(&mut Tx) -> Result<(), Error>;

/// A principal must read the source history (including its redo tip)
/// and independently be authorized to write each target row.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReplayAs {
    pub actor: Reader,
    pub source: BranchId,
}

/// Require an explicit choice of authority.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReplayActor<P = ReplayAs> {
    /// Admitted as this principal's own reads and writes.
    Principal(P),
    /// The home itself: no principal's rights are asked.
    System,
}

impl<P> ReplayActor<P> {
    fn principal(self) -> Option<P> {
        match self {
            Self::Principal(principal) => Some(principal),
            Self::System => None,
        }
    }
}

/// Reverting cannot recall an effect that may have been sent.
pub(super) fn custody_admits(
    root: &DbRoot,
    node: &CommitNode,
    reverting: bool,
) -> Result<(), Error> {
    for effect in &node.effects {
        let Some(row) = root.home_rows.get(&effect_key(*effect))? else {
            continue;
        };
        let record = decode_effect(row.cell())?;
        match check_effect_rewind(reverting, record.state().was_sent()) {
            CustodyVerdict::Admitted => {}
            CustodyVerdict::ExternalEffectCannotRewind => {
                return Err(Error::ExternalEffectCannotRewind {
                    commit: node.id,
                    effect: record.id(),
                })
            }
        }
    }
    Ok(())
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

impl Home {
    /// Clear the source read before looking up the selected commit.
    fn replay<Op: CommitOp>(
        &self,
        pass: &GatePass<Op>,
        (branch, commit): (BranchId, CommitId),
        replayed: Replayed,
        by: ReplayActor,
        note: Option<CommitNote<'_>>,
    ) -> Result<Receipt, Error> {
        let by = by.principal();
        let tx = self.begin_tx(pass, branch, by.map(|by| by.actor))?;
        let plan::Plan {
            tx,
            node,
            restamped,
            ..
        } = self
            .plan_replay(pass, tx, (commit, replayed), by, &Resolutions::new(), None)?
            .finish(note)?;
        let reverting = replayed == Replayed::Revert;
        // Custody again on the root the commit lands on: an effect claimed
        // since the replay began is sent, and its commit no longer rewinds.
        let source = match by {
            Some(by) if tx.schema().has_floors() => {
                Some((by.source, tx.opening_root().reference(by.source)?.head))
            }
            _ => None,
        };
        self.commit_with(
            pass,
            tx,
            Some(MergeSeal::Direct {
                review: None,
                restamped,
                from: by.map(|by| by.source),
                disclose: Some(&|tx, from| {
                    let by = by.ok_or(Error::ReleaseUnavailable)?;
                    self.disclose_disputes(tx, by.actor, by.source, Some(from))
                }),
            }),
            super::publish::group::FenceCheck::Replay {
                source,
                node,
                reverting,
            },
        )
        .into_result()
    }

    /// Apply the first-parent delta with an optional note under [`ReplayAs`].
    pub fn cherry_pick(
        &self,
        branch: BranchId,
        commit: CommitId,
        by: ReplayActor,
        note: Option<CommitNote<'_>>,
    ) -> Result<Receipt, Error> {
        let pass = admit::<CherryPickOp>(&self.shared.admission)?;
        self.replay(&pass, (branch, commit), Replayed::Pick, by, note)
    }

    /// Reverse the first-parent delta under [`ReplayAs`]. An effect that
    /// may have been sent returns [`Error::ExternalEffectCannotRewind`].
    pub fn revert_commit(
        &self,
        branch: BranchId,
        commit: CommitId,
        by: ReplayActor,
        note: Option<CommitNote<'_>>,
    ) -> Result<Receipt, Error> {
        let pass = admit::<RevertCommitOp>(&self.shared.admission)?;
        self.replay(&pass, (branch, commit), Replayed::Revert, by, note)
    }

    /// Merge the original source again after undo or revert under [`ReplayAs`].
    pub fn reapply_undone_merge(
        &self,
        branch: BranchId,
        merge: CommitId,
        by: ReplayActor,
        note: Option<CommitNote<'_>>,
    ) -> Result<Receipt, Error> {
        let pass = admit::<ReapplyMergeOp>(&self.shared.admission)?;
        self.replay(&pass, (branch, merge), Replayed::Reapply, by, note)
    }

    /// Commit the net change directly on the parent and close the gesture
    /// atomically. A moved, closed or replaced gesture returns `HeadMoved`.
    pub fn adopt_gesture(
        &self,
        gesture: BranchId,
        by: ReplayActor<Reader>,
        note: Option<CommitNote<'_>>,
    ) -> Result<Receipt, Error> {
        let by = by.principal();
        let pass = admit::<AdoptGestureOp>(&self.shared.admission)?;
        let root = self.root()?;
        let parent = root
            .reference(gesture)?
            .gesture_of
            .ok_or(Error::NotAGesture(gesture))?;
        let mut tx = self.begin_tx(&pass, parent, by)?;
        let root = tx.opening_root();
        let (into, from) = (tx.opening_ref().head, root.reference(gesture)?.head);
        let inputs = merge_inputs(root, (into, from), &root.graph.merge_bases(into, from)?)?;
        if let Some(actor) = by
            && tx.schema().has_floors()
        {
            let judged =
                Changes::merging(&inputs, None).authority_keys(tx.schema(), &inputs.source_keys)?;
            read_protected(
                &mut tx,
                actor.on(gesture, self.now()?),
                &inputs.source,
                &judged,
            )?;
        }
        tx.record_movement(CommitKind::GestureAdopt);
        tx.set_advance(Advancing {
            advance: Advance::GestureAdopt,
            // The fenced gesture head supplies import history. Adoption
            // publishes only the parent branch's net change.
            merge_source: None,
            adopts: Some((gesture, from)),
        })?;
        let unjudged = BTreeSet::new();
        let decided = (&Resolutions::new(), &unjudged);
        let merged = self.merge_on(
            &mut tx,
            &inputs,
            decided,
            super::merge_inputs::Planning::Compute,
        );
        if !matches!(&merged, Ok(conflicts) if conflicts.is_empty()) {
            if let Some(actor) = by {
                // S8: a law the adoption breaks is told as its conflicts are.
                let judged = inputs.told_keys(&tx, &merged)?;
                let target = tx.branch_draft().base().clone();
                let rows =
                    inputs.touched(tx.schema(), &judged, &target, Some(tx.branch_draft()))?;
                let reader = actor.on(parent, self.now()?);
                read_source(&mut tx, reader, &target, &rows)?;
                read_source(&mut tx, reader.on_branch(gesture), &inputs.source, &rows)?;
            }
            return Err(Error::MergeConflicts {
                conflicts: merged?.len(),
            });
        }
        let (_, mut restamped) = inputs.landing_keys(&tx)?;
        inputs.attempt_removals(&mut tx)?;
        super::merge_touches::note_landing(&mut tx, note, &mut restamped)?;
        self.commit_with(
            &pass,
            tx,
            Some(MergeSeal::Direct {
                review: None,
                disclose: None,
                restamped,
                from: Some(gesture),
            }),
            super::publish::group::FenceCheck::Ordinary,
        )
        .into_result()
    }
}
