//! Replaying one change onto a branch: cherry-pick, revert, re-applying an
//! undone merge and adopting a gesture. Each is a three-way merge of the
//! change onto the branch head, committed as an ordinary transaction. A
//! replay bound to a principal (`ReplayActor::Principal`) names the branch it
//! reads the change from: the lifecycle table's source-read requirement is
//! cleared for the actor first, the commit must be in that branch's history, and
//! the replayed writes are admitted on the target as the actor's own.

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_authz::Audience;
use worth_id::{BranchId, CommitId, EntityId};
use worth_merge::{check_effect_rewind, CustodyVerdict};

use super::merge_inputs::merge_inputs;
use super::merge_touches::{restamp_again, touched_rows, Changes};
use super::publish::Receipt;
use super::source_read::{read_protected, read_source};
use super::Home;
use crate::Error;
use worth_relational::decode_effect;
use worth_relational::effect_key;
use worth_relational::{
    admit, AdoptGestureOp, CherryPickOp, CommitOp, GatePass, ReapplyMergeOp, RevertCommitOp,
};
use worth_relational::{Advance, Advancing, DbRoot, MergeSeal, Tx};
use worth_relational::{CommitKind, CommitNode, Resolutions, SharedCounters};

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

/// On whose authority a change is replayed. Always named: a caller that
/// lost track of its principal cannot replay as the system by leaving it
/// out.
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

/// Refuses replaying `node` when the custody gate refuses one of its
/// effects: a revert never takes back an effect that may have been sent;
/// replaying a commit forward is always admitted.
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
        by: ReplayActor,
        note: Option<CommitNote<'_>>,
    ) -> Result<Receipt, Error> {
        let by = by.principal();
        let mut tx = self.begin_tx(pass, branch, by.map(|by| by.actor))?;
        let root = Arc::clone(tx.opening_root());
        let node = match by {
            None => root.commit(commit)?,
            Some(by) => {
                let policy = tx.schema().policy().clone();
                let reader = Audience::new(by.actor, by.source, self.now()?);
                tx.with_facts(|facts| pass.clear_source_read(facts, &policy, reader))??;
                root.branch_commit(by.source, commit)?
            }
        };
        let reverting = replayed == Replayed::Revert;
        let (advancing, kind) = replayed.advancing(&node)?;
        let parent = *node
            .parents
            .first()
            .ok_or(Error::Schema("the root commit changes nothing"))?;
        let parent = root.commit(parent)?;
        let (before, after) = (&parent.snapshot.rows, &node.snapshot.rows);
        let writes = node.writes.load()?;
        let mut keys = (writes.iter().filter(|write| !write.restamped))
            .map(|write| write.key)
            .collect();
        let shared = SharedCounters::replay(
            &root.graph,
            tx.opening_ref().head,
            &node,
            kind,
            tx.schema(),
            &mut keys,
        )?;
        let mut told = BTreeSet::new();
        if let Some(by) = by {
            // The replay carries the commit's rows out of the source: the
            // actor must read every one of them there, as a merge would.
            let sides = if reverting {
                [after, before]
            } else {
                [before, after]
            };
            // Keep the complete delta for reconciliation. A detached
            // edge or retired name needs admission even in an output phase.
            let mut judged = Changes::between(sides).authority_keys(tx.schema(), &keys)?;
            for write in writes.iter() {
                if judged.contains(&write.key)
                    && !tx
                        .schema()
                        .needs_admission(&write.key, write.phase == worth_relational::AUTHORED)?
                {
                    judged.to_mut().remove(&write.key);
                }
            }
            let rows = touched_rows(&judged, sides)?;
            let reader = Audience::new(by.actor, by.source, self.now()?);
            read_source(&mut tx, reader, &root.head(by.source)?.snapshot.rows, &rows)?;
            if tx.schema().has_floors() {
                for side in [before, after] {
                    read_protected(&mut tx, reader, side, &judged)?;
                }
            }
            told = judged.into_owned();
        }
        // Only past the source read: that the commit sent an effect is a
        // fact about its rows, told to no actor who may not read them.
        custody_admits(&root, &node, reverting)?;
        let rows = match replayed {
            Replayed::Revert => (std::slice::from_ref(after), before),
            Replayed::Pick | Replayed::Reapply => (std::slice::from_ref(before), after),
        };
        // The replay's own clock (a re-applied merge's Lamport clock
        // included) stamps every row it writes, the merged ones too.
        tx.record_movement(kind);
        tx.set_advance(advancing);
        let merged = self.three_way_on(
            &mut tx,
            rows,
            &keys,
            (&Resolutions::new(), &BTreeSet::new()),
            shared,
            super::merge_inputs::Planning::Compute,
        );
        if !matches!(&merged, Ok(conflicts) if conflicts.is_empty()) {
            if let Some(by) = by {
                // S8: that the target changed a row since, how many, or a
                // law the replay breaks there is told only to an actor
                // reading there each row it writes and each conflicting one.
                told.extend(merged.iter().flatten().map(|c| c.row_key()));
                let target = tx.branch_draft().base().clone();
                let rows = touched_rows(&told, [&target, before, after])?;
                let reader = Audience::new(by.actor, branch, self.now()?);
                read_source(&mut tx, reader, &target, &rows)?;
            }
            return Err(Error::MergeConflicts {
                conflicts: merged?.len(),
            });
        }
        // Whoever authored the replayed commit stands behind this one too.
        tx.record_replay(node.id);
        // Only a join orders histories, so only it stamps the rows it keeps.
        let mut restamped = match replayed {
            Replayed::Reapply => restamp_again(&mut tx, &writes, &keys)?,
            Replayed::Pick | Replayed::Revert => Vec::new(),
        };
        super::merge_touches::note_landing(&mut tx, note, &mut restamped)?;
        // Custody again on the root the commit lands on: an effect claimed
        // since the replay began is sent, and its commit no longer rewinds.
        let protected = tx.schema().has_floors();
        let source = match by {
            Some(by) if protected => Some((by.source, root.reference(by.source)?.head)),
            _ => None,
        };
        self.commit_with(
            pass,
            tx,
            Some(MergeSeal::Direct { restamped }),
            super::publish::group::FenceCheck::Replay {
                source,
                node,
                reverting,
            },
        )
        .into_result()
    }

    /// Applies what `commit` changed relative to its first parent onto
    /// `branch`'s head, with `note`, when given, written into the picking
    /// commit. Bound to a principal by `by`, it is refused unless the actor
    /// may read `by.source`, whose history holds `commit`, and write every
    /// row the pick writes on `branch` (see [`ReplayAs`]).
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
        by: ReplayActor,
        note: Option<CommitNote<'_>>,
    ) -> Result<Receipt, Error> {
        let pass = admit::<RevertCommitOp>(&self.shared.admission)?;
        self.replay(&pass, (branch, commit), Replayed::Revert, by, note)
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
        by: ReplayActor,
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
        by: ReplayActor<EntityId>,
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
                Audience::new(actor, gesture, self.now()?),
                &inputs.source,
                &judged,
            )?;
        }
        tx.record_movement(CommitKind::GestureAdopt);
        tx.set_advance(Advancing {
            advance: Advance::GestureAdopt,
            merge_source: None,
            adopts: Some((gesture, from)),
        });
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
                let reader = Audience::new(actor, parent, self.now()?);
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
            Some(MergeSeal::Direct { restamped }),
            super::publish::group::FenceCheck::Ordinary,
        )
        .into_result()
    }
}
