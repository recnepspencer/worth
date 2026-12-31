use super::*;

#[test]
fn first_repair_on_a_fork_and_next_repair_on_the_draft_reopen_only_changed_parts() {
    let (_home, actor) = start();
    let [x, y, z] = edit(&actor, |w| {
        Ok([
            w.insert(part("x", 0, 0))?,
            w.insert(part("y", 0, 0))?,
            w.insert(part("z", 0, 0))?,
        ])
    })
    .unwrap();
    let b = actor.branches();
    let design = b.create("design").unwrap();
    for (branch, value) in [(design, 2), (MAIN, 1)] {
        b.switch(branch).unwrap();
        edit(&actor, |w| {
            for part in [x, y, z] {
                w.set(part, Part::X, value)?;
            }
            Ok(())
        })
        .unwrap();
    }
    let earlier = b.review(design).unwrap();
    assert_eq!(earlier.field_conflicts().len(), 3);
    let mut choices = earlier.clone();
    for field in earlier.field_conflicts() {
        let side = if field.is(Part::X) == Some(z) {
            Side::Target
        } else {
            Side::Source
        };
        choices.choose(field, side).unwrap();
    }
    b.switch(design).unwrap();
    let draft = b.create("draft").unwrap();
    for (changed, value) in [(x, 3), (y, 4)] {
        b.switch(draft).unwrap();
        edit(&actor, |w| w.set(changed, Part::X, value)).unwrap();
        b.switch(MAIN).unwrap();
        let mut next = b.review(draft).unwrap();
        let result = next.carry(&choices).unwrap();
        assert_eq!(result.fields.len(), 1);
        let open = &result.fields[0];
        assert_eq!(open.is(Part::X), Some(changed));
        for field in next.field_conflicts() {
            let part = field.is(Part::X).unwrap();
            let expected = if part == changed {
                None
            } else if part == z {
                Some(Side::Target)
            } else {
                Some(Side::Source)
            };
            assert_eq!(next.chosen(field).unwrap(), expected);
        }
        next.choose(open, Side::Source).unwrap();
        choices = next;
    }
    b.ref_transaction()
        .unwrap()
        .land(choices.clone(), None)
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
        edit(&actor, |w| w.set(bolt, Part::Y, 7)).unwrap();
        let draft = b.create_withholding("draft", withheld).unwrap();
        b.switch(MAIN).unwrap();
        let old = b.review(design).unwrap();
        let mut choices = old.clone();
        choices
            .choose(&old.field_conflicts()[0], Side::Source)
            .unwrap();
        let source = if after_head == 1 { draft } else { other };
        assert_eq!(
            b.divergence(source).unwrap().bases,
            b.divergence(design).unwrap().bases
        );
        let mut now = b.review(source).unwrap();
        let result = now.carry(&choices).unwrap();
        assert_eq!(now.field_conflicts().len(), 1);
        let field = &now.field_conflicts()[0];
        assert_eq!(field.is(Part::X), Some(bolt));
        assert_eq!(
            now.chosen(field).unwrap(),
            (expected == 2).then_some(Side::Source)
        );
        assert_eq!(result.fields.len(), usize::from(expected == 0));
    }
}

#[test]
fn moving_the_target_reopens_the_same_field_on_design_and_its_fork() {
    let (_home, actor, design, bolt) = diverged(&RamDisk::new(), 1);
    let b = actor.branches();
    for (branch, value) in [(design, 2), (MAIN, 1)] {
        b.switch(branch).unwrap();
        edit(&actor, |w| w.set(bolt, Part::Y, value)).unwrap();
    }
    let old = b.review(design).unwrap();
    let mut choices = old.clone();
    for field in old.field_conflicts() {
        choices.choose(field, Side::Source).unwrap();
    }
    b.switch(design).unwrap();
    let draft = b.create("draft").unwrap();
    // The draft inherits the reviewed head, not this later tip.
    edit(&actor, |w| w.insert(part("later", 0, 0))).unwrap();
    b.switch(MAIN).unwrap();
    edit(&actor, |w| w.set(bolt, Part::Y, 3)).unwrap();
    for source in [design, draft] {
        let mut now = b.review(source).unwrap();
        let carried = now.carry(&choices).unwrap();
        assert_eq!(carried.fields.len(), 1);
        assert_eq!(carried.fields[0].is(Part::Y), Some(bolt));
        let x = now
            .field_conflicts()
            .iter()
            .find(|f| f.is(Part::X) == Some(bolt))
            .unwrap();
        assert_eq!(now.chosen(x).unwrap(), Some(Side::Source));
    }
}

#[test]
fn a_fork_needs_current_history_access_even_when_the_rows_remain_visible() {
    let (home, actor, design, _) = diverged(&RamDisk::new(), 1);
    let b = actor.branches();
    let old = b.review(design).unwrap();
    let mut choices = old.clone();
    choices
        .choose(&old.field_conflicts()[0], Side::Source)
        .unwrap();
    b.switch(design).unwrap();
    let draft = b.create("draft").unwrap();
    b.switch(MAIN).unwrap();
    let mut now = b.review(draft).unwrap();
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
    assert_eq!(now.carry(&choices).unwrap().fields, now.field_conflicts());
    home.govern(|tx| tx.revoke(original, id)).unwrap();
    assert!(now.carry(&choices).unwrap().fields.is_empty());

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
    assert_eq!(now.carry(&choices).unwrap().fields, now.field_conflicts());
}

#[test]
fn refresh_replays_earlier_answers_before_reopening_a_changed_question() {
    use worth_query_host::{LandingOutcome, SnapshotRead};
    for [left, right, pending, landed_x] in carry_cases("refreshCases") {
        let (_home, actor, source, bolt) = diverged(&RamDisk::new(), 42);
        let b = actor.branches();
        let first = partial(&actor, source, bolt, Side::Source);
        let (mut second, open) = first.refresh().unwrap();
        let [x] = &open.fields[..] else {
            panic!("only x is outstanding")
        };
        assert_eq!(x.is(Part::X), Some(bolt));
        second.choose(x, Side::Target).unwrap();
        for (branch, original, value) in [(source, 2, right), (MAIN, 1, left)] {
            b.switch(branch).unwrap();
            if value != original {
                edit(&actor, |w| w.set(bolt, Part::X, value)).unwrap();
            }
        }
        let (mut next, reopened) = second.refresh().unwrap();
        assert_eq!(reopened.fields.len(), usize::try_from(pending).unwrap());
        for field in reopened.fields {
            assert_eq!(field.is(Part::X), Some(bolt));
            assert_eq!(next.chosen(&field).unwrap(), None);
            next.choose(&field, Side::Source).unwrap();
        }
        let expected = (Some(42), landed_x);
        let shown = next
            .with_candidate(|pin| {
                let row = pin.view(bolt)?;
                Ok((row.cost.present(), row.x))
            })
            .unwrap();
        assert_eq!(shown, expected);
        assert!(matches!(
            b.land(next, None).unwrap(),
            LandingOutcome::Landed { .. }
        ));
        let row = actor.pin().unwrap().view(bolt).unwrap();
        assert_eq!((row.cost.present(), row.x), shown);
    }
}
