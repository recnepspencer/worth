//! Decisions survive only the question to which the reviewer answered.
use super::super::fixture::EDITED_ELSEWHERE;
use super::super::keyed_rows::edit;
use super::*;
use worth_query_decl::Counter;
use worth_query_host::MergeReview;

fn start() -> (Home<Cad>, Session<Cad>) {
    let home = open_on(RamMedia::new(&RamDisk::new()), config());
    let actor = home.session(principal(&home, "reviewer", OWNER)).unwrap();
    (home, actor)
}

fn save(actor: &Session<Cad>, source: BranchId, choices: &MergeReview<Cad>) -> MergeReview<Cad> {
    let branches = actor.branches();
    assert_eq!(choices.source().unwrap(), source);
    let digest = choices.clone().refresh().unwrap().0.digest();
    let saved = branches.save_merge_review_choices(choices).unwrap();
    assert_eq!(saved.digest(), digest);
    saved
}

#[test]
fn equal_eight_mm_alternatives_still_record_the_selected_source() {
    // Equal ordinary fields converge. A counter can have two equal totals
    // whose independent deltas overflow when combined.
    let (_home, actor) = start();
    let bolt = edit(&actor, |w| {
        w.insert(Part {
            revisions: Counter::new(8 - i64::MAX),
            ..part("travel in mm", 0, 0)
        })
    })
    .unwrap();
    let b = actor.branches();
    let source = b.create("travel").unwrap();
    for branch in [source, MAIN] {
        b.switch(branch).unwrap();
        edit(&actor, |w| w.add(bolt, Part::REVISIONS, i64::MAX)).unwrap();
        assert_eq!(
            actor.pin().unwrap().view(bolt).unwrap().revisions,
            Counter::new(8)
        );
    }
    let review = b.review(source).unwrap();
    let question = &review.field_conflicts()[0];
    assert_eq!(question.is(Part::REVISIONS), Some(bolt));
    let mut choices = review.clone();
    assert_eq!(choices.chosen(question).unwrap(), None);
    choices.choose(question, Side::Source).unwrap();
    assert_eq!(choices.chosen(question).unwrap(), Some(Side::Source));
    let saved = save(&actor, source, &choices);
    let resumed = b.resume_merge_review(source).unwrap().unwrap();
    for r in [&saved, &resumed] {
        assert_eq!(
            r.chosen(&r.field_conflicts()[0]).unwrap(),
            Some(Side::Source)
        );
    }
}

#[test]
fn a_repair_reopens_one_of_three_and_each_save_replaces_the_review_and_choices() {
    let (_home, actor, source, bolt) = diverged(&RamDisk::new(), 42);
    let b = actor.branches();
    for (branch, y) in [(source, 5), (MAIN, 6)] {
        b.switch(branch).unwrap();
        edit(&actor, |w| w.set(bolt, Part::Y, y)).unwrap();
    }
    let initial = b.review(source).unwrap();
    let mut choices = initial.clone();
    let cost = initial
        .field_conflicts()
        .iter()
        .find(|f| f.is(Part::COST).is_some())
        .unwrap();
    choices.choose(cost, Side::Source).unwrap();
    let earlier = save(&actor, source, &choices);
    assert_eq!(earlier.field_conflicts().len(), 3);
    assert_eq!(earlier.chosen(cost).unwrap_err().kind(), RefusalKind::Stale);
    let mut decisions = earlier.clone();
    for field in earlier.field_conflicts() {
        if earlier.chosen(field).unwrap().is_none() {
            decisions.choose(field, Side::Target).unwrap();
        }
    }
    edit(&actor, |w| w.set(bolt, Part::X, 9)).unwrap();
    let mut repaired = b.review(source).unwrap();
    let carried = repaired.carry(&decisions).unwrap();
    assert_eq!(
        b.resume_merge_review(source).unwrap_err().kind(),
        RefusalKind::Stale
    );
    let mut observed = Vec::new();
    for name in ["cost", "y", "x"] {
        let field = repaired
            .field_conflicts()
            .iter()
            .find(|f| f.field == name)
            .unwrap();
        observed.push(match repaired.chosen(field).unwrap() {
            None => 0,
            Some(Side::Target) => 1,
            Some(Side::Source) => 2,
        });
    }
    observed.push(carried.fields.len());
    assert_eq!(observed, [2, 1, 0, 1]);
    let open = &carried.fields[0];
    assert_eq!(open.is(Part::X), Some(bolt));
    repaired.choose(open, Side::Source).unwrap();
    let saved = save(&actor, source, &repaired);
    let mut choices = saved.clone();
    let x = saved
        .field_conflicts()
        .iter()
        .find(|f| f.is(Part::X).is_some())
        .unwrap();
    choices.choose(x, Side::Target).unwrap();
    let final_review = save(&actor, source, &choices);
    let resumed = b.resume_merge_review(source).unwrap().unwrap();
    assert_eq!(resumed.digest(), final_review.digest());
    b.ref_transaction().unwrap().land(resumed, None).unwrap();
    let row = actor.pin().unwrap().view(bolt).unwrap();
    assert_eq!((row.cost.present(), row.y, row.x), (Some(42), 6, 9));
}

#[test]
fn reversing_the_ordered_pair_reopens_every_question() {
    let (_home, actor, source, _) = diverged(&RamDisk::new(), 42);
    let b = actor.branches();
    let earlier = b.review(source).unwrap();
    let mut choices = earlier.clone();
    for field in earlier.field_conflicts() {
        choices.choose(field, Side::Source).unwrap();
    }
    b.switch(source).unwrap();
    let mut reversed = b.review(MAIN).unwrap();
    let carried = reversed.carry(&choices).unwrap();
    assert_eq!(carried.fields.len(), 2);
    for field in reversed.field_conflicts() {
        assert_eq!(reversed.chosen(field).unwrap(), None);
    }
}

#[test]
fn recreating_the_same_key_with_the_same_value_is_a_new_question() {
    let (_home, actor) = start();
    let bolt = edit(&actor, |w| w.insert_keyed(b"bolt", part("bolt", 0, 0))).unwrap();
    let b = actor.branches();
    let source = b.create("incoming").unwrap();
    for (branch, x) in [(source, 2), (MAIN, 1)] {
        b.switch(branch).unwrap();
        edit(&actor, |w| w.set(bolt, Part::X, x)).unwrap();
    }
    let earlier = b.review(source).unwrap();
    let mut choices = earlier.clone();
    choices
        .choose(&earlier.field_conflicts()[0], Side::Source)
        .unwrap();
    edit(&actor, |w| w.delete(bolt)).unwrap();
    let again = edit(&actor, |w| {
        w.insert_keyed(
            b"bolt",
            Part {
                x: 1,
                ..part("bolt", 0, 0)
            },
        )
    })
    .unwrap();
    assert_eq!(again, bolt);
    let mut now = b.review(source).unwrap();
    let carried = now.carry(&choices).unwrap();
    assert_eq!(carried.fields, now.field_conflicts());
    assert_eq!(now.chosen(&now.field_conflicts()[0]).unwrap(), None);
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
    let (moved, deleted) = edit(&actor, |w| {
        Ok((
            w.insert(part("moved", 0, 0))?,
            w.insert(part("deleted", 0, 0))?,
        ))
    })
    .unwrap();
    let branches = actor.branches();
    let source = branches.create("edit").unwrap();
    branches.switch(source).unwrap();
    edit(&actor, |w| {
        w.move_scope(moved, a)?;
        w.delete(deleted)
    })
    .unwrap();
    branches.switch(MAIN).unwrap();
    edit(&actor, |w| {
        w.move_scope(moved, b)?;
        w.set(deleted, Part::X, 1)?;
        w.set(deleted, Part::Y, 2)
    })
    .unwrap();
    let initial = branches.review(source).unwrap();
    assert_eq!(
        initial
            .conflicts()
            .iter()
            .filter(|c| c.edited_side().is_some())
            .count(),
        2
    );
    let mut choices = initial.clone();
    choices
        .choose_edge(initial.edge_conflicts().next().unwrap(), Side::Source)
        .unwrap();
    choices
        .choose_lifecycle(&initial.lifecycle_conflicts()[0], Side::Target)
        .unwrap();
    let saved = save(&actor, source, &choices);
    let earlier = branches.resume_merge_review(source).unwrap().unwrap();
    for r in [&saved, &earlier] {
        assert_eq!(
            r.chosen_edge(r.edge_conflicts().next().unwrap()).unwrap(),
            Some(Side::Source)
        );
        assert_eq!(
            r.chosen_lifecycle(&r.lifecycle_conflicts()[0]).unwrap(),
            Some(Side::Target)
        );
    }
    edit(&actor, |w| w.set(deleted, Part::Y, 3)).unwrap();
    let mut now = branches.review(source).unwrap();
    let carried = now.carry(&earlier).unwrap();
    assert_eq!(
        now.chosen_edge(now.edge_conflicts().next().unwrap())
            .unwrap(),
        Some(Side::Source)
    );
    assert!(carried.edges.is_empty());
    assert_eq!(carried.lifecycle.len(), 1);
    let life = &carried.lifecycle[0];
    assert_eq!(now.chosen_lifecycle(life).unwrap(), None);
    let check = now.clone().refresh().unwrap().0;
    assert_eq!(check.conflicts().len(), 2);
    now.choose_lifecycle(life, Side::Source).unwrap();
    save(&actor, source, &now);
}

#[test]
fn advancing_only_the_shared_base_reopens_the_same_alternatives() {
    let (_home, actor) = start();
    let bolt = edit(&actor, |w| w.insert(part("bolt", 0, 0))).unwrap();
    let b = actor.branches();
    let source = b.create("incoming").unwrap();
    let common = b.create("common").unwrap();
    for (branch, x) in [(source, 2), (MAIN, 1)] {
        b.switch(branch).unwrap();
        edit(&actor, |w| w.set(bolt, Part::X, x)).unwrap();
    }
    let before = b.review(source).unwrap();
    let mut choices = before.clone();
    choices
        .choose(&before.field_conflicts()[0], Side::Source)
        .unwrap();
    b.switch(common).unwrap();
    edit(&actor, |w| w.insert(part("unrelated", 0, 0))).unwrap();
    for branch in [source, MAIN] {
        b.switch(branch).unwrap();
        b.merge_branch(common, None, None).unwrap();
    }
    let mut after = b.review(source).unwrap();
    let carried = after.carry(&choices).unwrap();
    assert_eq!(carried.fields.len(), 1);
    let reopened = &carried.fields[0];
    assert_eq!(reopened.is(Part::X), Some(bolt));
    assert_eq!(after.chosen(reopened).unwrap(), None);
}

#[test]
fn carried_and_prerequisite_choices_install_the_approved_cells() {
    for [left, right, own, cost, x, pending, landed_cost, landed_x] in carry_cases("carryCases") {
        let (_home, actor, source, bolt) = diverged(&RamDisk::new(), 42);
        let b = actor.branches();
        let old = b.review(source).unwrap();
        let mut prior = old.clone();
        for field in old.field_conflicts() {
            let side = if field.is(Part::COST).is_some() {
                Side::Source
            } else {
                Side::Target
            };
            prior.choose(field, side).unwrap();
        }
        for (branch, before, after) in [(source, 2, right), (MAIN, 1, left)] {
            b.switch(branch).unwrap();
            if before != after {
                edit(&actor, |w| w.set(bolt, Part::X, after)).unwrap();
            }
        }
        let prerequisite = (own == 1).then(|| partial(&actor, source, bolt, Side::Target));
        let mut now = match prerequisite {
            Some(review) => review.refresh().unwrap().0,
            None => b.review(source).unwrap(),
        };
        let result = now.carry(&prior).unwrap();
        assert_eq!(result.fields.len(), usize::try_from(pending).unwrap());
        // Saving exposes even the prerequisite handles to chosen().
        let saved = save(&actor, source, &now);
        assert_eq!(saved.field_conflicts().len(), 2);
        for field in saved.field_conflicts() {
            let code = match saved.chosen(field).unwrap() {
                None => 0,
                Some(Side::Target) => 1,
                Some(Side::Source) => 2,
            };
            assert_eq!(
                code,
                if field.is(Part::COST).is_some() {
                    cost
                } else {
                    x
                }
            );
        }
        for field in &result.fields {
            assert_eq!(field.is(Part::X), Some(bolt));
            now.choose(field, Side::Source).unwrap();
        }
        b.ref_transaction()
            .unwrap()
            .land(now.clone(), None)
            .unwrap();
        let row = actor.pin().unwrap().view(bolt).unwrap();
        assert_eq!((row.cost.present(), row.x), (Some(landed_cost), landed_x));
    }
}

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
