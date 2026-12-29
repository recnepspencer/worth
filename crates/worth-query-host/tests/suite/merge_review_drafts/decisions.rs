//! Decisions survive only the question to which the reviewer answered.
use super::super::fixture::EDITED_ELSEWHERE;
use super::super::keyed_rows::edit;
use super::*;
use worth_query_decl::Counter;
use worth_query_host::{MergeResolutions, MergeReview};

fn start() -> (Home<Cad>, Session<Cad>) {
    let home = open_on(RamMedia::new(&RamDisk::new()), config());
    let actor = home.session(principal(&home, "reviewer", OWNER)).unwrap();
    (home, actor)
}

fn save(
    actor: &Session<Cad>,
    source: BranchId,
    choices: &MergeResolutions<Cad>,
) -> MergeReview<Cad> {
    let branches = actor.branches();
    let digest = branches
        .preview_merge(source, Some(choices))
        .unwrap()
        .digest();
    let saved = branches
        .save_merge_review_choices(source, choices, digest)
        .unwrap();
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
    let review = b.preview_merge(source, None).unwrap();
    let question = &review.field_conflicts()[0];
    assert_eq!(question.is(Part::REVISIONS), Some(bolt));
    let mut choices = review.resolutions();
    assert_eq!(review.chosen(&choices, question).unwrap(), None);
    review.choose(&mut choices, question, Side::Source).unwrap();
    assert_eq!(
        review.chosen(&choices, question).unwrap(),
        Some(Side::Source)
    );
    let saved = save(&actor, source, &choices);
    let resumed = b.resume_merge_review(source).unwrap().unwrap();
    for r in [&saved, &resumed] {
        assert_eq!(
            r.chosen(&r.resolutions(), &r.field_conflicts()[0]).unwrap(),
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
    let initial = b.preview_merge(source, None).unwrap();
    let mut choices = initial.resolutions();
    let cost = initial
        .field_conflicts()
        .iter()
        .find(|f| f.is(Part::COST).is_some())
        .unwrap();
    initial.choose(&mut choices, cost, Side::Source).unwrap();
    let earlier = save(&actor, source, &choices);
    assert_eq!(earlier.field_conflicts().len(), 3);
    let first = &earlier.field_conflicts()[0];
    assert_eq!(
        earlier.chosen(&choices, first).unwrap_err().kind(),
        RefusalKind::Stale
    );
    assert_eq!(
        earlier
            .chosen(&earlier.resolutions(), cost)
            .unwrap_err()
            .kind(),
        RefusalKind::Stale
    );
    assert!(matches!(earlier.carry(&initial, &earlier.resolutions()),
        Err(worth_query_host::Error::Relational(e)) if matches!(*e, worth_relational::Error::MergePlanChanged)));
    let mut decisions = earlier.resolutions();
    for field in earlier.field_conflicts() {
        if earlier.chosen(&decisions, field).unwrap().is_none() {
            earlier.choose(&mut decisions, field, Side::Target).unwrap();
        }
    }
    edit(&actor, |w| w.set(bolt, Part::X, 9)).unwrap();
    let repaired = b.preview_merge(source, None).unwrap();
    let mut carried = repaired.carry(&earlier, &decisions).unwrap();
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
        observed.push(match repaired.chosen(&carried.choices, field).unwrap() {
            None => 0,
            Some(Side::Target) => 1,
            Some(Side::Source) => 2,
        });
    }
    observed.push(carried.reopened.fields.len());
    assert_eq!(observed, [2, 1, 0, 1]);
    let open = &carried.reopened.fields[0];
    assert_eq!(open.is(Part::X), Some(bolt));
    repaired
        .choose(&mut carried.choices, open, Side::Source)
        .unwrap();
    let saved = save(&actor, source, &carried.choices);
    let mut choices = saved.resolutions();
    let x = saved
        .field_conflicts()
        .iter()
        .find(|f| f.is(Part::X).is_some())
        .unwrap();
    saved.choose(&mut choices, x, Side::Target).unwrap();
    let final_review = save(&actor, source, &choices);
    let resumed = b.resume_merge_review(source).unwrap().unwrap();
    assert_eq!(resumed.digest(), final_review.digest());
    b.merge_branch(
        source,
        Some(&resumed.resolutions()),
        Some(resumed.digest()),
        None,
    )
    .unwrap();
    let row = actor.pin().unwrap().view(bolt).unwrap();
    assert_eq!((row.cost.present(), row.y, row.x), (Some(42), 6, 9));
}

#[test]
fn reversing_the_ordered_pair_reopens_every_question() {
    let (_home, actor, source, _) = diverged(&RamDisk::new(), 42);
    let b = actor.branches();
    let earlier = b.preview_merge(source, None).unwrap();
    let mut choices = earlier.resolutions();
    for field in earlier.field_conflicts() {
        earlier.choose(&mut choices, field, Side::Source).unwrap();
    }
    b.switch(source).unwrap();
    let reversed = b.preview_merge(MAIN, None).unwrap();
    let carried = reversed.carry(&earlier, &choices).unwrap();
    assert_eq!(carried.reopened.fields.len(), 2);
    for field in reversed.field_conflicts() {
        assert_eq!(reversed.chosen(&carried.choices, field).unwrap(), None);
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
    let earlier = b.preview_merge(source, None).unwrap();
    let mut choices = earlier.resolutions();
    earlier
        .choose(&mut choices, &earlier.field_conflicts()[0], Side::Source)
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
    let now = b.preview_merge(source, None).unwrap();
    let carried = now.carry(&earlier, &choices).unwrap();
    assert_eq!(carried.reopened.fields, now.field_conflicts());
    assert_eq!(
        now.chosen(&carried.choices, &now.field_conflicts()[0])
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
    let initial = branches.preview_merge(source, None).unwrap();
    assert_eq!(
        initial
            .conflicts()
            .iter()
            .filter(|c| c.edited_side().is_some())
            .count(),
        2
    );
    let mut choices = initial.resolutions();
    initial
        .choose_edge(
            &mut choices,
            initial.edge_conflicts().next().unwrap(),
            Side::Source,
        )
        .unwrap();
    initial
        .choose_lifecycle(
            &mut choices,
            &initial.lifecycle_conflicts()[0],
            Side::Target,
        )
        .unwrap();
    let saved = save(&actor, source, &choices);
    let earlier = branches.resume_merge_review(source).unwrap().unwrap();
    for r in [&saved, &earlier] {
        let choices = r.resolutions();
        assert_eq!(
            r.chosen_edge(&choices, r.edge_conflicts().next().unwrap())
                .unwrap(),
            Some(Side::Source)
        );
        assert_eq!(
            r.chosen_lifecycle(&choices, &r.lifecycle_conflicts()[0])
                .unwrap(),
            Some(Side::Target)
        );
    }
    edit(&actor, |w| w.set(deleted, Part::Y, 3)).unwrap();
    let now = branches.preview_merge(source, None).unwrap();
    let mut carried = now.carry(&earlier, &earlier.resolutions()).unwrap();
    assert_eq!(
        now.chosen_edge(&carried.choices, now.edge_conflicts().next().unwrap())
            .unwrap(),
        Some(Side::Source)
    );
    assert!(carried.reopened.edges.is_empty());
    assert_eq!(carried.reopened.lifecycle.len(), 1);
    let life = &carried.reopened.lifecycle[0];
    assert_eq!(now.chosen_lifecycle(&carried.choices, life).unwrap(), None);
    let check = branches
        .preview_merge(source, Some(&carried.choices))
        .unwrap();
    assert_eq!(check.conflicts().len(), 2);
    now.choose_lifecycle(&mut carried.choices, life, Side::Source)
        .unwrap();
    save(&actor, source, &carried.choices);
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
    let before = b.preview_merge(source, None).unwrap();
    let mut choices = before.resolutions();
    before
        .choose(&mut choices, &before.field_conflicts()[0], Side::Source)
        .unwrap();
    b.switch(common).unwrap();
    edit(&actor, |w| w.insert(part("unrelated", 0, 0))).unwrap();
    for branch in [source, MAIN] {
        b.switch(branch).unwrap();
        b.merge_branch(common, None, None, None).unwrap();
    }
    let after = b.preview_merge(source, None).unwrap();
    let carried = after.carry(&before, &choices).unwrap();
    assert_eq!(carried.reopened.fields.len(), 1);
    let reopened = &carried.reopened.fields[0];
    assert_eq!(reopened.is(Part::X), Some(bolt));
    assert_eq!(after.chosen(&carried.choices, reopened).unwrap(), None);
}

#[test]
fn carried_and_prerequisite_choices_install_the_approved_cells() {
    for [left, right, own, cost, x, pending, landed_cost, landed_x] in carry_cases("carryCases") {
        let (_home, actor, source, bolt) = diverged(&RamDisk::new(), 42);
        let b = actor.branches();
        let old = b.preview_merge(source, None).unwrap();
        let mut prior = old.resolutions();
        for field in old.field_conflicts() {
            let side = if field.is(Part::COST).is_some() {
                Side::Source
            } else {
                Side::Target
            };
            old.choose(&mut prior, field, side).unwrap();
        }
        for (branch, before, after) in [(source, 2, right), (MAIN, 1, left)] {
            b.switch(branch).unwrap();
            if before != after {
                edit(&actor, |w| w.set(bolt, Part::X, after)).unwrap();
            }
        }
        let prerequisite = (own == 1).then(|| partial(&actor, source, bolt, Side::Target));
        let now = b.preview_merge(source, prerequisite.as_ref()).unwrap();
        let mut result = now.carry(&old, &prior).unwrap();
        assert_eq!(
            result.reopened.fields.len(),
            usize::try_from(pending).unwrap()
        );
        // Saving exposes even the prerequisite handles to chosen().
        let saved = save(&actor, source, &result.choices);
        assert_eq!(saved.field_conflicts().len(), 2);
        for field in saved.field_conflicts() {
            let code = match saved.chosen(&saved.resolutions(), field).unwrap() {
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
        for field in &result.reopened.fields {
            assert_eq!(field.is(Part::X), Some(bolt));
            now.choose(&mut result.choices, field, Side::Source)
                .unwrap();
        }
        let digest = b
            .preview_merge(source, Some(&result.choices))
            .unwrap()
            .digest();
        b.merge_branch(source, Some(&result.choices), Some(digest), None)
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
    let mut earlier = b.preview_merge(design, None).unwrap();
    assert_eq!(earlier.field_conflicts().len(), 3);
    let mut choices = earlier.resolutions();
    for field in earlier.field_conflicts() {
        let side = if field.is(Part::X) == Some(z) {
            Side::Target
        } else {
            Side::Source
        };
        earlier.choose(&mut choices, field, side).unwrap();
    }
    b.switch(design).unwrap();
    let draft = b.create("draft").unwrap();
    for (changed, value) in [(x, 3), (y, 4)] {
        b.switch(draft).unwrap();
        edit(&actor, |w| w.set(changed, Part::X, value)).unwrap();
        b.switch(MAIN).unwrap();
        let next = b.preview_merge(draft, None).unwrap();
        let mut result = next.carry(&earlier, &choices).unwrap();
        assert_eq!(result.reopened.fields.len(), 1);
        let open = &result.reopened.fields[0];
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
            assert_eq!(next.chosen(&result.choices, field).unwrap(), expected);
        }
        next.choose(&mut result.choices, open, Side::Source)
            .unwrap();
        earlier = next;
        choices = result.choices;
    }
    b.merge_branch(draft, Some(&choices), None, None).unwrap();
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
        let old = b.preview_merge(design, None).unwrap();
        let mut choices = old.resolutions();
        old.choose(&mut choices, &old.field_conflicts()[0], Side::Source)
            .unwrap();
        let source = if after_head == 1 { draft } else { other };
        assert_eq!(
            b.divergence(source).unwrap().bases,
            b.divergence(design).unwrap().bases
        );
        let now = b.preview_merge(source, None).unwrap();
        let result = now.carry(&old, &choices).unwrap();
        assert_eq!(now.field_conflicts().len(), 1);
        let field = &now.field_conflicts()[0];
        assert_eq!(field.is(Part::X), Some(bolt));
        assert_eq!(
            now.chosen(&result.choices, field).unwrap(),
            (expected == 2).then_some(Side::Source)
        );
        assert_eq!(result.reopened.fields.len(), usize::from(expected == 0));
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
    let old = b.preview_merge(design, None).unwrap();
    let mut choices = old.resolutions();
    for field in old.field_conflicts() {
        old.choose(&mut choices, field, Side::Source).unwrap();
    }
    b.switch(design).unwrap();
    let draft = b.create("draft").unwrap();
    // The draft inherits the reviewed head, not this later tip.
    edit(&actor, |w| w.insert(part("later", 0, 0))).unwrap();
    b.switch(MAIN).unwrap();
    edit(&actor, |w| w.set(bolt, Part::Y, 3)).unwrap();
    for source in [design, draft] {
        let now = b.preview_merge(source, None).unwrap();
        let carried = now.carry(&old, &choices).unwrap();
        assert_eq!(carried.reopened.fields.len(), 1);
        assert_eq!(carried.reopened.fields[0].is(Part::Y), Some(bolt));
        let x = now
            .field_conflicts()
            .iter()
            .find(|f| f.is(Part::X) == Some(bolt))
            .unwrap();
        assert_eq!(now.chosen(&carried.choices, x).unwrap(), Some(Side::Source));
    }
}

#[test]
fn a_fork_needs_current_history_access_even_when_the_rows_remain_visible() {
    let (home, actor, design, _) = diverged(&RamDisk::new(), 1);
    let b = actor.branches();
    let old = b.preview_merge(design, None).unwrap();
    let mut choices = old.resolutions();
    old.choose(&mut choices, &old.field_conflicts()[0], Side::Source)
        .unwrap();
    b.switch(design).unwrap();
    let draft = b.create("draft").unwrap();
    b.switch(MAIN).unwrap();
    let now = b.preview_merge(draft, None).unwrap();
    let gov = home.governance();
    let id = gov.grant_id(b"withheld history");
    let original = GrantTarget::Branch(design);
    gov.grant(&Grant::deny(
        id,
        actor.principal(),
        Rights::of(&[Ability::Read]),
        original,
    ))
    .unwrap();
    assert_eq!(
        now.carry(&old, &choices).unwrap().reopened.fields,
        now.field_conflicts()
    );
    gov.revoke(original, id).unwrap();
    assert!(now
        .carry(&old, &choices)
        .unwrap()
        .reopened
        .fields
        .is_empty());

    // A branch deny would also hide the rows. Keep Enter and Merge on
    // main, with row access independently granted on the scope.
    let target = GrantTarget::Branch(MAIN);
    gov.revoke(target, gov.grant_id(b"reviewer@main")).unwrap();
    grant(
        &home,
        ("merger", actor.principal()),
        &[Ability::Merge],
        target,
    );
    assert_eq!(
        now.carry(&old, &choices).unwrap().reopened.fields,
        now.field_conflicts()
    );
}
