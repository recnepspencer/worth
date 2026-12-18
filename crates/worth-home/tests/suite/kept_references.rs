//! A branch row's reference to a home record outlives a merge that keeps
//! the row, and holds the record there as taking it did.

use worth_home::{ForkNote, Home, MergeOptions, ReplayActor};
use worth_id::{BranchId, EntityId, TableId};
use worth_relational::{DurabilityPolicy, Error, Side, Tx, MAIN};
use worth_value::Value;

use super::fixture::{home, label, labelled, text, LABEL};
use super::moved_entities::{keeping, ELSEWHERE};

const RECORD: EntityId = EntityId::new(TableId::new(70), 1, 0);

/// A node of `MAIN` referencing the record, and a fork of it.
fn referencing() -> (Home, EntityId, BranchId) {
    let home = home();
    home.act(MAIN, |tx| tx.put_record(RECORD, vec![text("shared")]))
        .unwrap();
    let node = labelled(&home, "holder", 1);
    home.act(MAIN, |tx| tx.reference_record(node, RECORD))
        .unwrap();
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    (home, node, fork)
}

/// `changer` moves or relabels the node, the other branch deletes it.
fn diverge(home: &Home, node: EntityId, fork: BranchId, changer: Side, moves: bool) {
    let (changes, deletes) = match changer {
        Side::Target => (MAIN, fork),
        Side::Source => (fork, MAIN),
    };
    home.act(changes, |tx| match moves {
        true => tx.move_scope(node, ELSEWHERE),
        false => tx.put(node, LABEL, vec![text("edited"), Value::Int(2)]),
    })
    .unwrap();
    home.act(deletes, |tx| tx.delete(node)).unwrap();
}

fn settled(home: &Home, fork: BranchId, side: Side) -> MergeOptions<'static> {
    MergeOptions {
        resolutions: keeping(home, fork, side),
        ..MergeOptions::default()
    }
}

#[test]
fn a_record_a_kept_entity_references_cannot_be_deleted() {
    for changer in [Side::Target, Side::Source] {
        for moves in [true, false] {
            for kept in [Side::Target, Side::Source] {
                let case = (changer, moves, kept);
                let (home, node, fork) = referencing();
                diverge(&home, node, fork, changer, moves);
                let options = settled(&home, fork, kept);
                home.merge_branch(MAIN, fork, &options, None).unwrap();
                // Only `MAIN`'s reference is left to hold the record.
                home.act(fork, |tx| match changer {
                    Side::Target => Ok(()),
                    Side::Source => tx.unreference_record(node, RECORD),
                })
                .unwrap();
                let deleted = home.act(MAIN, |tx| tx.delete_record(RECORD));
                if kept == changer {
                    assert!(
                        matches!(
                            deleted,
                            Err(Error::StillReferencedByBranches { record, .. }) if record == RECORD
                        ),
                        "{case:?}: {deleted:?}"
                    );
                    home.act(MAIN, |tx| tx.delete(node)).unwrap();
                    home.act(MAIN, |tx| tx.delete_record(RECORD)).unwrap();
                } else {
                    deleted.unwrap();
                }
            }
        }
    }
}

/// The fork lets go once it has merged, so only the landed reference is
/// left to hold the record.
#[test]
fn a_reference_only_the_source_took_lands_plainly_and_holds_its_record() {
    let (home, node, fork) = referencing();
    let (holder, _) = home
        .act(fork, |tx| {
            let holder = label(tx, "other", 1);
            tx.reference_record(holder, RECORD)?;
            Ok(holder)
        })
        .unwrap();
    home.act(MAIN, |tx| tx.unreference_record(node, RECORD))
        .unwrap();
    home.merge_branch(MAIN, fork, &MergeOptions::default(), None)
        .unwrap();
    home.act(fork, |tx| {
        tx.unreference_record(node, RECORD)?;
        tx.unreference_record(holder, RECORD)
    })
    .unwrap();
    let deletes = || home.act(MAIN, |tx| tx.delete_record(RECORD));
    let refused = deletes();
    assert!(
        matches!(refused, Err(Error::StillReferencedByBranches { record, .. }) if record == RECORD),
        "{refused:?}"
    );
    home.act(MAIN, |tx| tx.unreference_record(holder, RECORD))
        .unwrap();
    deletes().unwrap();
}

/// The merge reads the fork's reference, then the fork lets go of the
/// record and the record is deleted, all before the merge publishes.
#[test]
fn a_merge_landing_a_reference_refuses_once_its_record_is_deleted() {
    for conflicted in [true, false] {
        let (home, node, fork) = referencing();
        let (holder, options) = if conflicted {
            diverge(&home, node, fork, Side::Source, true);
            (node, settled(&home, fork, Side::Source))
        } else {
            // A reference only the fork takes lands without a conflict.
            home.act(MAIN, |tx| tx.unreference_record(node, RECORD))
                .unwrap();
            let (holder, _) = home
                .act(fork, |tx| {
                    tx.unreference_record(node, RECORD)?;
                    let holder = label(tx, "other", 1);
                    tx.reference_record(holder, RECORD)?;
                    Ok(holder)
                })
                .unwrap();
            (holder, MergeOptions::default())
        };
        let mut deletes = |_: &mut Tx| {
            home.act(fork, |tx| tx.unreference_record(holder, RECORD))?;
            home.act(MAIN, |tx| tx.delete_record(RECORD))?;
            Ok(())
        };
        let merged = home.merge_branch(MAIN, fork, &options, Some(&mut deletes));
        assert!(matches!(merged, Err(Error::Conflict(_))), "{merged:?}");
        let mut now = home.begin(MAIN, None).unwrap();
        assert_eq!(now.record(RECORD).unwrap(), None);
        assert_eq!(now.scope_of(holder).unwrap(), None);
    }
}

#[test]
fn a_pick_of_a_reference_to_a_deleted_record_is_refused() {
    let (home, node, fork) = referencing();
    let (holder, taken) = home
        .act(fork, |tx| {
            let holder = label(tx, "other", 1);
            tx.reference_record(holder, RECORD)?;
            Ok(holder)
        })
        .unwrap();
    for (branch, from) in [(fork, holder), (fork, node), (MAIN, node)] {
        home.act(branch, |tx| tx.unreference_record(from, RECORD))
            .unwrap();
    }
    home.act(MAIN, |tx| tx.delete_record(RECORD)).unwrap();
    let picked = home.cherry_pick(MAIN, taken.commit().unwrap(), ReplayActor::System, None);
    assert!(
        matches!(picked, Err(Error::UnknownEntity(record)) if record == RECORD),
        "{picked:?}"
    );
}
