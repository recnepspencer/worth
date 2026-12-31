//! Decisions survive only the question to which the reviewer answered.
use super::super::fixture::{text, CadOp, EDITED_ELSEWHERE};
use super::super::keyed_rows::edit;
use super::*;
use worth_query_decl::Counter;
use worth_query_host::ConflictReview;
use worth_query_ops::OpsConflictReviewExt;

fn start() -> (Home<Cad>, Session<Cad>) {
    let home = open_on(RamMedia::new(&RamDisk::new()), config());
    let actor = home.session(principal(&home, "reviewer", OWNER)).unwrap();
    (home, actor)
}

fn save(
    actor: &Session<Cad>,
    source: BranchId,
    choices: &ConflictReview<Cad>,
) -> ConflictReview<Cad> {
    let branches = actor.branches();
    assert_eq!(choices.source().unwrap(), source);
    let digest = {
        let mut _r = choices.clone_merge().unwrap();
        _r.refresh().unwrap();
        _r
    }
    .digest()
    .unwrap();
    let saved = branches.save_merge_review_choices(choices).unwrap();
    assert_eq!(saved.digest().unwrap(), digest);
    saved
}

#[test]
fn equal_eight_mm_alternatives_still_record_the_selected_source() {
    // Equal ordinary fields converge. A counter can have two equal totals
    // whose independent deltas overflow when combined.
    let (_home, actor) = start();
    let bolt = edit(
        &actor,
        vec![CadOp::InsertPartWithRevisions {
            scope: None,
            name: text("travel in mm"),
            revisions: 8 - i64::MAX,
        }],
    )
    .unwrap()
    .parts[0];
    let b = actor.branches();
    let source = b.create("travel").unwrap();
    for branch in [source, MAIN] {
        b.switch(branch).unwrap();
        edit(
            &actor,
            vec![CadOp::AddPartRevisions {
                part: bolt,
                delta: i64::MAX,
            }],
        )
        .unwrap();
        assert_eq!(
            actor.pin().unwrap().view(bolt).unwrap().revisions,
            Counter::new(8)
        );
    }
    let review = b
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    let question = review
        .conflicts()
        .iter()
        .find(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
        .unwrap();
    assert_eq!(question.matches_field(Part::REVISIONS), Some(bolt));
    let mut choices = review.clone_merge().unwrap();
    assert_eq!(choices.chosen(question).unwrap(), None);
    choices.resolve(question, Side::Source).unwrap();
    assert_eq!(
        choices.chosen(question).unwrap(),
        Some(worth_query_host::Resolution::Side(Side::Source))
    );
    let saved = save(&actor, source, &choices);
    let resumed = b.resume_merge_review(source).unwrap().unwrap();
    for r in [&saved, &resumed] {
        assert_eq!(
            r.chosen(
                r.conflicts()
                    .iter()
                    .find(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
                    .unwrap()
            )
            .unwrap(),
            Some(worth_query_host::Resolution::Side(Side::Source))
        );
    }
}

#[test]
fn a_repair_reopens_one_of_three_and_each_save_replaces_the_review_and_choices() {
    let (_home, actor, source, bolt) = diverged(&RamDisk::new(), 42);
    let b = actor.branches();
    for (branch, y) in [(source, 5), (MAIN, 6)] {
        b.switch(branch).unwrap();
        edit(&actor, vec![CadOp::SetPartY { part: bolt, y }]).unwrap();
    }
    let initial = b
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    let mut choices = initial.clone_merge().unwrap();
    let cost = initial
        .conflicts()
        .iter()
        .find(|f| f.matches_field(Part::COST).is_some())
        .unwrap();
    choices.resolve(cost, Side::Source).unwrap();
    let earlier = save(&actor, source, &choices);
    assert_eq!(
        earlier
            .conflicts()
            .iter()
            .filter(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
            .count(),
        3
    );
    let mut decisions = earlier.clone_merge().unwrap();
    for field in earlier
        .conflicts()
        .iter()
        .filter(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
    {
        if earlier.chosen(field).unwrap().is_none() {
            decisions.resolve(field, Side::Target).unwrap();
        }
    }
    edit(&actor, vec![CadOp::SetPartX { part: bolt, x: 9 }]).unwrap();
    let mut repaired = b
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    let carried = repaired.carry_merge(&decisions).unwrap();
    assert_eq!(
        b.resume_merge_review(source).unwrap_err().kind(),
        RefusalKind::Stale
    );
    let mut observed = Vec::new();
    for name in ["cost", "y", "x"] {
        let field = repaired
            .conflicts()
            .iter()
            .find(
                |f| matches!(f, worth_query_host::Conflict::Field { field, .. } if *field == name),
            )
            .unwrap();
        observed.push(match repaired.chosen(field).unwrap() {
            None => 0,
            Some(worth_query_host::Resolution::Side(Side::Target)) => 1,
            Some(worth_query_host::Resolution::Side(Side::Source)) => 2,
            Some(worth_query_host::Resolution::Derived(_)) => 3,
        });
    }
    observed.push(carried.len());
    assert_eq!(observed, [2, 1, 0, 1]);
    let open = &carried[0];
    assert_eq!(open.matches_field(Part::X), Some(bolt));
    repaired.resolve(open, Side::Source).unwrap();
    let saved = save(&actor, source, &repaired);
    let mut choices = saved.clone_merge().unwrap();
    let x = saved
        .conflicts()
        .iter()
        .find(|f| f.matches_field(Part::X).is_some())
        .unwrap();
    choices.resolve(x, Side::Target).unwrap();
    let final_review = save(&actor, source, &choices);
    let resumed = b.resume_merge_review(source).unwrap().unwrap();
    assert_eq!(resumed.digest().unwrap(), final_review.digest().unwrap());
    b.ref_transaction().unwrap().land(resumed, None).unwrap();
    let row = actor.pin().unwrap().view(bolt).unwrap();
    assert_eq!((row.cost.present(), row.y, row.x), (Some(42), 6, 9));
}

#[test]
fn reversing_the_ordered_pair_reopens_every_question() {
    let (_home, actor, source, _) = diverged(&RamDisk::new(), 42);
    let b = actor.branches();
    let earlier = b
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    let mut choices = earlier.clone_merge().unwrap();
    for field in earlier
        .conflicts()
        .iter()
        .filter(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
    {
        choices.resolve(field, Side::Source).unwrap();
    }
    b.switch(source).unwrap();
    let mut reversed = b
        .review(worth_query_host::ReviewTarget::Merge(MAIN))
        .unwrap();
    let carried = reversed.carry_merge(&choices).unwrap();
    assert_eq!(carried.len(), 2);
    for field in reversed
        .conflicts()
        .iter()
        .filter(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
    {
        assert_eq!(reversed.chosen(field).unwrap(), None);
    }
}

#[test]
fn recreating_the_same_key_with_the_same_value_is_a_new_question() {
    let (_home, actor) = start();
    let bolt = edit(
        &actor,
        vec![CadOp::InsertPartKeyed {
            scope: None,
            key: text("bolt"),
            name: text("bolt"),
            x: 0,
            y: 0,
            cost: None,
        }],
    )
    .unwrap()
    .parts[0];
    let b = actor.branches();
    let source = b.create("incoming").unwrap();
    for (branch, x) in [(source, 2), (MAIN, 1)] {
        b.switch(branch).unwrap();
        edit(&actor, vec![CadOp::SetPartX { part: bolt, x }]).unwrap();
    }
    let earlier = b
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    let mut choices = earlier.clone_merge().unwrap();
    choices
        .resolve(
            earlier
                .conflicts()
                .iter()
                .find(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
                .unwrap(),
            Side::Source,
        )
        .unwrap();
    edit(&actor, vec![CadOp::DeletePart { part: bolt }]).unwrap();
    let again = edit(
        &actor,
        vec![CadOp::InsertPartKeyed {
            scope: None,
            key: text("bolt"),
            name: text("bolt"),
            x: 1,
            y: 0,
            cost: None,
        }],
    )
    .unwrap()
    .parts[0];
    assert_eq!(again, bolt);
    let mut now = b
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    let carried = now.carry_merge(&choices).unwrap();
    assert_eq!(carried, now.conflicts());
    assert_eq!(
        now.chosen(
            now.conflicts()
                .iter()
                .find(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
                .unwrap()
        )
        .unwrap(),
        None
    );
}

#[test]
fn a_placement_carries_but_an_edited_delete_bundle_reopens_as_one() {
    let (home, actor) = start();
    let [a, b] = EDITED_ELSEWHERE;
    for (label, scope) in [("a", a), ("b", b)] {
        grant(
            &home,
            (label, actor.principal()),
            OWNER,
            GrantTarget::Scope(scope),
        );
    }
    let res = edit(
        &actor,
        vec![
            CadOp::InsertPart {
                scope: None,
                name: text("moved"),
                x: 0,
                y: 0,
                cost: None,
                notes: None,
            },
            CadOp::InsertPart {
                scope: None,
                name: text("deleted"),
                x: 0,
                y: 0,
                cost: None,
                notes: None,
            },
        ],
    )
    .unwrap();
    let (moved, deleted) = (res.parts[0], res.parts[1]);
    let branches = actor.branches();
    let source = branches.create("edit").unwrap();
    branches.switch(source).unwrap();
    edit(
        &actor,
        vec![
            CadOp::MovePartScope {
                part: moved,
                scope: a.get(),
            },
            CadOp::DeletePart { part: deleted },
        ],
    )
    .unwrap();
    branches.switch(MAIN).unwrap();
    edit(
        &actor,
        vec![
            CadOp::MovePartScope {
                part: moved,
                scope: b.get(),
            },
            CadOp::SetPartX {
                part: deleted,
                x: 1,
            },
            CadOp::SetPartY {
                part: deleted,
                y: 2,
            },
        ],
    )
    .unwrap();
    let initial = branches
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    assert_eq!(
        initial
            .conflicts()
            .iter()
            .filter(|c| matches!(c, worth_query_host::Conflict::Delete { .. }))
            .count(),
        1
    );
    let mut choices = initial.clone_merge().unwrap();
    choices
        .resolve(
            initial
                .conflicts()
                .iter()
                .find(|c| matches!(c, worth_query_host::Conflict::Relation { .. }))
                .unwrap(),
            Side::Source,
        )
        .unwrap();
    choices
        .resolve(
            initial
                .conflicts()
                .iter()
                .find(|c| matches!(c, worth_query_host::Conflict::Delete { .. }))
                .unwrap(),
            Side::Target,
        )
        .unwrap();
    let saved = save(&actor, source, &choices);
    let earlier = branches.resume_merge_review(source).unwrap().unwrap();
    for r in [&saved, &earlier] {
        assert_eq!(
            r.chosen(
                r.conflicts()
                    .iter()
                    .find(|c| matches!(c, worth_query_host::Conflict::Relation { .. }))
                    .unwrap()
            )
            .unwrap(),
            Some(worth_query_host::Resolution::Side(Side::Source))
        );
        assert_eq!(
            r.chosen(
                r.conflicts()
                    .iter()
                    .find(|c| matches!(c, worth_query_host::Conflict::Delete { .. }))
                    .unwrap()
            )
            .unwrap(),
            Some(worth_query_host::Resolution::Side(Side::Target))
        );
    }
    edit(
        &actor,
        vec![CadOp::SetPartY {
            part: deleted,
            y: 3,
        }],
    )
    .unwrap();
    let mut now = branches
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    let carried = now.carry_merge(&earlier).unwrap();
    assert_eq!(
        now.chosen(
            now.conflicts()
                .iter()
                .find(|c| matches!(c, worth_query_host::Conflict::Relation { .. }))
                .unwrap()
        )
        .unwrap(),
        Some(worth_query_host::Resolution::Side(Side::Source))
    );
    assert_eq!(carried.len(), 1);
    let life = &carried[0];
    assert!(matches!(life, worth_query_host::Conflict::Delete { .. }));
    assert_eq!(now.chosen(life).unwrap(), None);
    let check = {
        let mut _r = now.clone_merge().unwrap();
        _r.refresh().unwrap();
        _r
    };
    assert_eq!(check.conflicts().len(), 1);
    now.resolve(life, Side::Source).unwrap();
    let _ = save(&actor, source, &now);
}

#[test]
fn advancing_only_the_shared_base_reopens_the_same_alternatives() {
    let (_home, actor) = start();
    let bolt = edit(
        &actor,
        vec![CadOp::InsertPart {
            scope: None,
            name: text("bolt"),
            x: 0,
            y: 0,
            cost: None,
            notes: None,
        }],
    )
    .unwrap()
    .parts[0];
    let b = actor.branches();
    let source = b.create("incoming").unwrap();
    let common = b.create("common").unwrap();
    for (branch, x) in [(source, 2), (MAIN, 1)] {
        b.switch(branch).unwrap();
        edit(&actor, vec![CadOp::SetPartX { part: bolt, x }]).unwrap();
    }
    let before = b
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    let mut choices = before.clone_merge().unwrap();
    choices
        .resolve(
            before
                .conflicts()
                .iter()
                .find(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
                .unwrap(),
            Side::Source,
        )
        .unwrap();
    b.switch(common).unwrap();
    edit(
        &actor,
        vec![CadOp::InsertPart {
            scope: None,
            name: text("unrelated"),
            x: 0,
            y: 0,
            cost: None,
            notes: None,
        }],
    )
    .unwrap();
    for branch in [source, MAIN] {
        b.switch(branch).unwrap();
        b.merge_branch(common, None, None).unwrap();
    }
    let mut after = b
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    let carried = after.carry_merge(&choices).unwrap();
    assert_eq!(carried.len(), 1);
    let reopened = &carried[0];
    assert_eq!(reopened.matches_field(Part::X), Some(bolt));
    assert_eq!(after.chosen(reopened).unwrap(), None);
}

#[test]
fn carried_and_prerequisite_choices_install_the_approved_cells() {
    for [left, right, own, cost, x, pending, landed_cost, landed_x] in carry_cases("carryCases") {
        let (_home, actor, source, bolt) = diverged(&RamDisk::new(), 42);
        let b = actor.branches();
        let old = b
            .review(worth_query_host::ReviewTarget::Merge(source))
            .unwrap();
        let mut prior = old.clone_merge().unwrap();
        for field in old
            .conflicts()
            .iter()
            .filter(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
        {
            let side = if field.matches_field(Part::COST).is_some() {
                Side::Source
            } else {
                Side::Target
            };
            prior.resolve(field, side).unwrap();
        }
        for (branch, before, after) in [(source, 2, right), (MAIN, 1, left)] {
            b.switch(branch).unwrap();
            if before != after {
                edit(
                    &actor,
                    vec![CadOp::SetPartX {
                        part: bolt,
                        x: after,
                    }],
                )
                .unwrap();
            }
        }
        let prerequisite = (own == 1).then(|| partial(&actor, source, bolt, Side::Target));
        let mut now = match prerequisite {
            Some(mut review) => {
                review.refresh().unwrap();
                review
            }
            None => b
                .review(worth_query_host::ReviewTarget::Merge(source))
                .unwrap(),
        };
        let result = now.carry_merge(&prior).unwrap();
        assert_eq!(result.len(), usize::try_from(pending).unwrap());
        // Saving exposes even the prerequisite handles to chosen().
        let saved = save(&actor, source, &now);
        assert_eq!(
            saved
                .conflicts()
                .iter()
                .filter(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
                .count(),
            2
        );
        for field in saved
            .conflicts()
            .iter()
            .filter(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
        {
            let code = match saved.chosen(field).unwrap() {
                None => 0,
                Some(worth_query_host::Resolution::Side(Side::Target)) => 1,
                Some(worth_query_host::Resolution::Side(Side::Source)) => 2,
                Some(worth_query_host::Resolution::Derived(_)) => 3,
            };
            assert_eq!(
                code,
                if field.matches_field(Part::COST).is_some() {
                    cost
                } else {
                    x
                }
            );
        }
        for field in &result {
            assert_eq!(field.matches_field(Part::X), Some(bolt));
            now.resolve(field, Side::Source).unwrap();
        }
        b.ref_transaction()
            .unwrap()
            .land(now.clone_merge().unwrap(), None)
            .unwrap();
        let row = actor.pin().unwrap().view(bolt).unwrap();
        assert_eq!((row.cost.present(), row.x), (Some(landed_cost), landed_x));
    }
}

mod fork_repairs;
