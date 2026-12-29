//! A draft may go on with an action on another head, or for another session.
//! It keeps the nonce the action was opened with. One taken up from another
//! draft, and what that draft settled, come along together or not at all.
use super::reused_answers::{joined, merging, scaled, Runs, World};
use super::*;
use std::sync::atomic::Ordering;
use worth_authz::PurposeId;
use worth_relational::{settle_unsealed, MergeBranchOp, Reader};

impl World {
    /// The head after somebody else has added a member.
    fn moved_on(&self) -> Arc<DbRoot> {
        let mut tx = self.db.begin(&self.base, 7);
        joined(&mut tx, self.team);
        self.db.publish(&self.base, &self.db.seal(tx), 2)
    }

    /// An edit under nonce 3 that takes up what one under nonce 2 settled.
    fn borrowing(&self) -> Tx {
        let mut tx = self.edit(3);
        assert!(tx.offer(self.settled(2).rehearsal().unwrap().clone()));
        tx
    }

    /// A merge of the head into itself, drafted for `purpose`.
    fn merge_for(&self, purpose: u32, nonce: u64) -> Tx {
        let who = actor().map(|who| who.with_purpose(Some(PurposeId::new(purpose))));
        (self.db).begin_for::<MergeBranchOp>(who, &self.base, nonce)
    }

    fn drafted_for(&self, purpose: u32, nonce: u64) -> Tx {
        let mut tx = self.merge_for(purpose, nonce);
        tx.set_advance(merging(self.reference().head)).unwrap();
        tx.put(self.member, SCORE, vec![Value::Int(5)]).unwrap();
        tx
    }
}

fn settle(tx: &mut Tx) {
    settle_unsealed(tx, &unbounded(ExecutionRequestPolicy::Serial)).unwrap();
}

#[test]
fn a_draft_moved_to_a_newer_head_leaves_a_borrowed_nonce_behind() {
    let here = World::new(scaled(1, &Runs::default()));
    let newer = here.moved_on();
    let moved = |tx: Tx| tx.on_newer_head(newer.clone(), &here.db.pins).unwrap();
    let born = here.born(moved(here.borrowing()));
    assert_eq!(born, here.born(moved(here.edit(3))));
    assert_ne!(born, here.born(moved(here.edit(2))));
}

#[test]
fn rows_named_by_a_borrowed_nonce_stay_on_the_head_it_was_borrowed_on() {
    let here = World::new(scaled(1, &Runs::default()));
    let newer = here.moved_on();
    let moved = |tx: &Tx, root: &Arc<DbRoot>| tx.on_newer_head(root.clone(), &here.db.pins);
    let mut tx = here.borrowing();
    tx.create_child(MEMBER, here.team).unwrap();
    assert_eq!(moved(&tx, &newer).err(), Some(Error::MergePlanChanged));

    // Carried on the same head, both came along.
    let same = moved(&tx, &here.base).unwrap();
    assert!(same.rehearsal().is_some());
    assert_eq!(here.born(same), here.born(tx));

    let mut own = here.edit(3);
    own.create_child(MEMBER, here.team).unwrap();
    assert!(moved(&own, &newer).is_ok());
}

#[test]
fn drafts_carried_apart_never_name_a_row_alike() {
    let here = World::new(scaled(1, &Runs::default()));
    let turns: [fn(&World, &mut Tx); 3] = [
        |_, _| {},
        |here, tx| tx.set_advance(merging(here.reference().head)).unwrap(),
        |_, tx| tx.settle_for(Some(Reader::new(ACTOR))).unwrap(),
    ];
    for (at, turn) in turns.iter().enumerate() {
        let born = |nonce| {
            let carried = here.edit(nonce);
            let mut tx = carried
                .on_newer_head(here.base.clone(), &here.db.pins)
                .unwrap();
            turn(&here, &mut tx);
            here.born(tx)
        };
        assert_ne!(born(2), born(3), "turn {at}");
        assert_eq!(born(2), here.born(here.edit(2)), "turn {at}");
    }
}

#[test]
fn an_action_resumed_for_another_purpose_takes_up_no_answer_of_the_first() {
    let runs = Runs::default();
    let here = World::new(scaled(1, &runs));
    let mut first = here.drafted_for(1, 2);
    settle(&mut first);
    let ran = [1, 2].map(|purpose| {
        let mut tx = here.merge_for(purpose, 3);
        tx.resume_merge(&first).unwrap();
        runs.store(0, Ordering::Relaxed);
        settle(&mut tx);
        runs.load(Ordering::Relaxed)
    });
    assert_eq!(ran, [0, 1], "resumed for the first purpose, then another");
}

#[test]
fn rows_named_by_a_borrowed_nonce_are_resumed_only_for_the_purpose_they_were_named_for() {
    let here = World::new(scaled(1, &Runs::default()));
    let mut first = here.drafted_for(1, 2);
    settle(&mut first);
    let mut draft = here.drafted_for(1, 3);
    assert!(draft.offer(first.rehearsal().unwrap().clone()));
    draft.create_child(MEMBER, here.team).unwrap();

    let mut other = here.merge_for(2, 4);
    assert_eq!(other.resume_merge(&draft), Err(Error::MergePlanChanged));
    // The refusal left it as it was begun.
    assert_eq!(here.born(other), here.born(here.merge_for(2, 4)));
    let mut same = here.merge_for(1, 4);
    same.resume_merge(&draft).unwrap();
    assert_eq!(here.born(same), here.born(draft));
}
