//! Declared invariants hold over what a merge, a cherry-pick or a revert
//! leaves, not only over what a batch writes (G7): two branches that each
//! keep a cross-row budget on their own refuse to combine past it, and
//! the refusal lands nothing on the target.

use worth_query_decl::{Ability, EntityRef};
use worth_query_host::{BranchId, CommitId, Error, Session, MAIN};

use super::fixture::{editor_home, principal, Cad, CadOp, CadOps, EditCad, Hole, Part, EDITOR};

/// A merger on a home holding one plate on `main`, with a `feature`
/// branch forked from it.
fn plate_and_feature() -> (Session<Cad>, EntityRef<Part>, BranchId) {
    let (home, _) = editor_home();
    let rights = [EDITOR, &[Ability::Merge]].concat();
    let merger = home.session(principal(&home, "merger", &rights)).unwrap();
    let plate = merger
        .act(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("plate"),
            x: 0,
            y: 0,
        })
        .unwrap();
    let feature = merger.branches().create("feature").unwrap();
    (merger, plate, feature)
}

/// Drills hole `slot` `depth` deep into `plate` on the session's branch;
/// answers the hole and the commit that drilled it.
fn drill(
    session: &Session<Cad>,
    plate: EntityRef<Part>,
    slot: u16,
    depth: i64,
) -> (EntityRef<Hole>, CommitId) {
    let (res, committed) = session
        .observe_publication(|session| {
            session.act(EditCad {
                batch: CadOps {
                    ops: vec![CadOp::InsertHole {
                        scope: None,
                        part: plate,
                        slot,
                        depth,
                    }],
                },
            })
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    (res.holes[0], committed.commit().unwrap())
}

/// Whether `refused` is the drill budget refusing a total of `total`.
fn over_budget<T: std::fmt::Debug>(refused: Result<T, Error>, total: i64) {
    match refused {
        Err(ref e) if e.invariant().is_some() => {
            let v = e.invariant().unwrap();
            assert_eq!(v.rule(), "cad.drill_budget");
            assert!(v.message().contains(&total.to_string()), "{}", v.message());
        }
        other => panic!("expected the drill budget to refuse, got {other:?}"),
    }
}

#[test]
fn a_merge_of_two_branches_each_within_budget_refuses_past_it() {
    let (merger, plate, feature) = plate_and_feature();
    merger.branches().switch(feature).unwrap();
    drill(&merger, plate, 1, 60);
    merger.branches().switch(MAIN).unwrap();
    drill(&merger, plate, 2, 60);
    let head = merger.pin().unwrap().commit();
    let merged = merger.branches().merge_branch(feature, None, None);
    over_budget(merged, 120);
    assert_eq!(merger.pin().unwrap().commit(), head, "nothing landed");
}

#[test]
fn a_merge_within_budget_still_lands() {
    let (merger, plate, feature) = plate_and_feature();
    merger.branches().switch(feature).unwrap();
    drill(&merger, plate, 1, 40);
    merger.branches().switch(MAIN).unwrap();
    drill(&merger, plate, 2, 60);
    merger.branches().merge_branch(feature, None, None).unwrap();
}

#[test]
fn a_cherry_pick_past_the_budget_refuses() {
    let (merger, plate, feature) = plate_and_feature();
    merger.branches().switch(feature).unwrap();
    let (_, picked) = drill(&merger, plate, 1, 60);
    merger.branches().switch(MAIN).unwrap();
    drill(&merger, plate, 2, 60);
    over_budget(merger.branches().cherry_pick(picked), 120);
}

#[test]
fn a_revert_past_the_budget_refuses() {
    let (merger, plate, _) = plate_and_feature();
    let (hole, _) = drill(&merger, plate, 1, 60);
    let (_, shallower) = merger
        .observe_publication(|session| {
            session.act(crate::suite::fixture::EditCad {
                batch: crate::suite::fixture::CadOps {
                    ops: vec![crate::suite::fixture::CadOp::SetHoleDepth { hole, depth: 30 }],
                },
            })
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    drill(&merger, plate, 2, 70);
    over_budget(
        merger.branches().revert_commit(shallower.commit().unwrap()),
        130,
    );
}
