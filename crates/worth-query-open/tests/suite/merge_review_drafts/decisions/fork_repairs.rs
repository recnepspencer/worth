use super::*;
use worth_query_ops::{OpsConflictReviewExt, OpsSessionBranchesExt};

#[test]
fn first_repair_on_a_fork_and_next_repair_on_the_draft_reopen_only_changed_parts() {
    let (_home, actor) = start();
    let res = edit(
        &actor,
        vec![
            CadOp::InsertPart {
                scope: None,
                name: text("x"),
                x: 0,
                y: 0,
                cost: None,
                notes: None,
            },
            CadOp::InsertPart {
                scope: None,
                name: text("y"),
                x: 0,
                y: 0,
                cost: None,
                notes: None,
            },
            CadOp::InsertPart {
                scope: None,
                name: text("z"),
                x: 0,
                y: 0,
                cost: None,
                notes: None,
            },
        ],
    )
    .unwrap();
    let [x, y, z] = [res.parts[0], res.parts[1], res.parts[2]];
    let b = actor.branches();
    let design = b.create("design").unwrap();
    for (branch, value) in [(design, 2), (MAIN, 1)] {
        b.switch(branch).unwrap();
        edit(
            &actor,
            [x, y, z]
                .into_iter()
                .map(|part| CadOp::SetPartX { part, x: value })
                .collect(),
        )
        .unwrap();
    }
    let earlier = b
        .review(worth_query_host::ReviewTarget::Merge(design))
        .unwrap();
    assert_eq!(
        earlier
            .conflicts()
            .iter()
            .filter(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
            .count(),
        3
    );
    let mut choices = earlier.clone_merge().unwrap();
    for field in earlier
        .conflicts()
        .iter()
        .filter(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
    {
        let side = if field.matches_field(Part::X) == Some(z) {
            Side::Target
        } else {
            Side::Source
        };
        choices.resolve(field, side).unwrap();
    }
    b.switch(design).unwrap();
    let draft = b.create("draft").unwrap();
    for (changed, value) in [(x, 3), (y, 4)] {
        b.switch(draft).unwrap();
        edit(
            &actor,
            vec![CadOp::SetPartX {
                part: changed,
                x: value,
            }],
        )
        .unwrap();
        b.switch(MAIN).unwrap();
        let mut next = b
            .review(worth_query_host::ReviewTarget::Merge(draft))
            .unwrap();
        let result = next.carry_merge(&choices).unwrap();
        assert_eq!(result.len(), 1);
        let open = &result[0];
        assert_eq!(open.matches_field(Part::X), Some(changed));
        for field in next
            .conflicts()
            .iter()
            .filter(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
        {
            let part = field.matches_field(Part::X).unwrap();
            let expected = if part == changed {
                None
            } else if part == z {
                Some(worth_query_host::Resolution::Side(Side::Target))
            } else {
                Some(worth_query_host::Resolution::Side(Side::Source))
            };
            assert_eq!(next.chosen(field).unwrap(), expected);
        }
        next.resolve(open, Side::Source).unwrap();
        choices = next;
    }
    b.ref_transaction()
        .unwrap()
        .land(choices.clone_merge().unwrap(), None)
        .unwrap();
    let pin = actor.pin().unwrap();
    assert_eq!([x, y, z].map(|p| pin.view(p).unwrap().x), [3, 4, 1]);
}

#[test]
fn only_a_disclosed_descendant_can_carry_identical_questions() {
    for [after_head, readable, expected] in carry_cases("forkCases") {
        let (_home, actor, design, bolt) = diverged(&RamDisk::new(), 1);
        let b = actor.branches();
        b.switch(design).unwrap();
        // Both forks inherit the exact same disputed x, including its stamp.
        // Only draft includes the unrelated edit at the reviewed head.
        let withheld = if readable == 1 {
            Rights::NONE
        } else {
            Rights::of(&[Ability::Read])
        };
        let other = b.create_withholding("other", withheld).unwrap();
        edit(&actor, vec![CadOp::SetPartY { part: bolt, y: 7 }]).unwrap();
        let draft = b.create_withholding("draft", withheld).unwrap();
        b.switch(MAIN).unwrap();
        let old = b
            .review(worth_query_host::ReviewTarget::Merge(design))
            .unwrap();
        let mut choices = old.clone_merge().unwrap();
        choices
            .resolve(
                old.conflicts()
                    .iter()
                    .find(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
                    .unwrap(),
                Side::Source,
            )
            .unwrap();
        let source = if after_head == 1 { draft } else { other };
        assert_eq!(
            b.divergence(source).unwrap().bases,
            b.divergence(design).unwrap().bases
        );
        let mut now = b
            .review(worth_query_host::ReviewTarget::Merge(source))
            .unwrap();
        let result = now.carry_merge(&choices).unwrap();
        assert_eq!(
            now.conflicts()
                .iter()
                .filter(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
                .count(),
            1
        );
        let field = now
            .conflicts()
            .iter()
            .find(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
            .unwrap();
        assert_eq!(field.matches_field(Part::X), Some(bolt));
        assert_eq!(
            now.chosen(field).unwrap(),
            (expected == 2).then_some(worth_query_host::Resolution::Side(Side::Source))
        );
        assert_eq!(result.len(), usize::from(expected == 0));
    }
}

#[test]
fn moving_the_target_reopens_the_same_field_on_design_and_its_fork() {
    let (_home, actor, design, bolt) = diverged(&RamDisk::new(), 1);
    let b = actor.branches();
    for (branch, value) in [(design, 2), (MAIN, 1)] {
        b.switch(branch).unwrap();
        edit(
            &actor,
            vec![CadOp::SetPartY {
                part: bolt,
                y: value,
            }],
        )
        .unwrap();
    }
    let old = b
        .review(worth_query_host::ReviewTarget::Merge(design))
        .unwrap();
    let mut choices = old.clone_merge().unwrap();
    for field in old
        .conflicts()
        .iter()
        .filter(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
    {
        choices.resolve(field, Side::Source).unwrap();
    }
    b.switch(design).unwrap();
    let draft = b.create("draft").unwrap();
    // The draft inherits the reviewed head, not this later tip.
    edit(
        &actor,
        vec![CadOp::InsertPart {
            scope: None,
            name: text("later"),
            x: 0,
            y: 0,
            cost: None,
            notes: None,
        }],
    )
    .unwrap();
    b.switch(MAIN).unwrap();
    edit(&actor, vec![CadOp::SetPartY { part: bolt, y: 3 }]).unwrap();
    for source in [design, draft] {
        let mut now = b
            .review(worth_query_host::ReviewTarget::Merge(source))
            .unwrap();
        let carried = now.carry_merge(&choices).unwrap();
        assert_eq!(carried.len(), 1);
        assert_eq!(carried[0].matches_field(Part::Y), Some(bolt));
        let x = now
            .conflicts()
            .iter()
            .find(|f| f.matches_field(Part::X) == Some(bolt))
            .unwrap();
        assert_eq!(
            now.chosen(x).unwrap(),
            Some(worth_query_host::Resolution::Side(Side::Source))
        );
    }
}

#[test]
fn a_fork_needs_current_history_access_even_when_the_rows_remain_visible() {
    let (home, actor, design, _) = diverged(&RamDisk::new(), 1);
    let b = actor.branches();
    let old = b
        .review(worth_query_host::ReviewTarget::Merge(design))
        .unwrap();
    let mut choices = old.clone_merge().unwrap();
    choices
        .resolve(
            old.conflicts()
                .iter()
                .find(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
                .unwrap(),
            Side::Source,
        )
        .unwrap();
    b.switch(design).unwrap();
    let draft = b.create("draft").unwrap();
    b.switch(MAIN).unwrap();
    let mut now = b
        .review(worth_query_host::ReviewTarget::Merge(draft))
        .unwrap();
    let id = worth_query_host::grant_named(b"withheld history");
    let original = GrantTarget::Branch(design);
    home.govern(|tx| {
        tx.grant(&Grant::deny(
            id,
            actor.principal(),
            Rights::of(&[Ability::Read]),
            original,
        ))
    })
    .unwrap();
    assert_eq!(now.carry_merge(&choices).unwrap(), now.conflicts());
    home.govern(|tx| tx.revoke(original, id)).unwrap();
    assert!(now.carry_merge(&choices).unwrap().is_empty());

    // A branch deny would also hide the rows. Keep Enter and Merge on
    // main, with row access independently granted on the scope.
    let target = GrantTarget::Branch(MAIN);
    home.govern(|tx| tx.revoke(target, worth_query_host::grant_named(b"reviewer@main")))
        .unwrap();
    grant(
        &home,
        ("merger", actor.principal()),
        &[Ability::Merge],
        target,
    );
    assert_eq!(now.carry_merge(&choices).unwrap(), now.conflicts());
}

#[test]
fn refresh_replays_earlier_answers_before_reopening_a_changed_question() {
    use worth_query_host::{LandingOutcome, SnapshotRead};
    for [left, right, pending, landed_x] in carry_cases("refreshCases") {
        let (_home, actor, source, bolt) = diverged(&RamDisk::new(), 42);
        let b = actor.branches();
        let mut second = partial(&actor, source, bolt, Side::Source);
        let open = second.refresh().unwrap();
        let [x] = &open[..] else {
            panic!("only x is outstanding")
        };
        assert_eq!(x.matches_field(Part::X), Some(bolt));
        second.resolve(x, Side::Target).unwrap();
        for (branch, original, value) in [(source, 2, right), (MAIN, 1, left)] {
            b.switch(branch).unwrap();
            if value != original {
                edit(
                    &actor,
                    vec![CadOp::SetPartX {
                        part: bolt,
                        x: value,
                    }],
                )
                .unwrap();
            }
        }
        let reopened = second.refresh().unwrap();
        assert_eq!(reopened.len(), usize::try_from(pending).unwrap());
        for field in reopened {
            assert_eq!(field.matches_field(Part::X), Some(bolt));
            assert_eq!(second.chosen(&field).unwrap(), None);
            second.resolve(&field, Side::Source).unwrap();
        }
        let expected = (Some(42), landed_x);
        let shown = second
            .with_candidate(|pin| {
                let row = pin.view(bolt)?;
                Ok((row.cost.present(), row.x))
            })
            .unwrap();
        assert_eq!(shown, expected);
        assert!(matches!(
            second.commit(None, None).unwrap(),
            LandingOutcome::Landed { .. }
        ));
        let row = actor.pin().unwrap().view(bolt).unwrap();
        assert_eq!((row.cost.present(), row.x), shown);
    }
}
