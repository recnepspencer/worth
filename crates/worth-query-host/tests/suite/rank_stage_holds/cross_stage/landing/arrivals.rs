//! Removing a row on main puts its ownership key in the merge plan.
//! Only a source change, including a new reference, can bring it back.
use super::*;

#[test]
fn a_merge_cannot_give_a_target_only_retirement_to_an_unnamed_row() {
    land(Change::Merge);
}

#[test]
fn adopting_a_gesture_cannot_give_a_target_only_retirement_to_an_unnamed_row() {
    land(Change::Adopt);
}

#[test]
fn a_merged_note_brings_its_unchanged_endpoint_through_a_probe_miss() {
    land(Change::Note);
}

#[test]
fn merging_a_removed_note_cannot_bring_back_its_endpoint() {
    land(Change::MergeRemoval);
}

#[test]
fn picking_a_removed_note_cannot_bring_back_its_endpoint() {
    land(Change::PickRemoval);
}

#[test]
fn a_row_unchanged_since_one_merge_base_cannot_supply_an_arrival() {
    land(Change::CrissCross);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Change {
    Merge,
    Adopt,
    Note,
    MergeRemoval,
    PickRemoval,
    CrissCross,
}

fn land(change: Change) {
    let Landing {
        s,
        frame,
        first,
        last,
        seen,
    } = setup(Route::Probe);
    let who = s.principal();
    let branches = s.branches();
    let fixed = |bias| {
        s.act::<Annotate, _>(Run::Fresh, who, None, |d| d.set(last, Member::BIAS, bias))
            .and_then(Acted::executed)
            .unwrap();
    };
    let draft = if change == Change::CrissCross {
        // Fork before z exists. Main changes the frame (base one), while
        // the draft gains z (base two). Merge the original heads both ways.
        let draft = branches.create("plans").unwrap();
        s.act::<Annotate, _>(Run::Fresh, who, None, |d| d.set(frame, Frame::REVISION, 1))
            .and_then(Acted::executed)
            .unwrap();
        branches.switch(draft).unwrap();
        Some(draft)
    } else {
        None
    };
    fixed(if change == Change::Note { 2 } else { 1 });
    let pin = s.pin().unwrap();
    let original = pin.query(Studs).unwrap().rows()[2].id().unwrap();
    let name = pin.name_of(original.id()).unwrap();
    assert_eq!(name.is_some(), change != Change::Note);

    let remove = matches!(change, Change::MergeRemoval | Change::PickRemoval);
    if remove {
        s.act::<Annotate, _>(Run::Fresh, who, None, |d| d.relate::<Note>(frame, original))
            .and_then(Acted::executed)
            .unwrap();
        assert!(s.pin().unwrap().edge::<Note>(frame, original).unwrap());
    }

    // The fixed placement keeps z unchanged on the source. Main drops it
    // by clearing the override, so only the landing runs the new plan.
    let plan = |d: &mut worth_query_host::Draft<'_, Authored, Annotate>| {
        d.set(first, Member::PLAN, text("t:2"))?;
        if remove {
            d.unrelate::<Note>(frame, original)?;
        }
        if change == Change::Note {
            d.set(last, Member::PLAN, text("z:9"))?;
            d.relate::<Note>(frame, original)
        } else {
            d.set(last, Member::PLAN, text("y:8=z0|y:8"))
        }
    };
    let retire = || {
        fixed(0);
        assert_eq!(s.pin().unwrap().query(Studs).unwrap().rows().len(), 2);
        seen.lock().unwrap().clear();
    };
    if change == Change::Adopt {
        let gesture = s.begin_gesture().unwrap();
        gesture
            .act::<Annotate, _>(Run::Fresh, who, None, plan)
            .and_then(Acted::executed)
            .unwrap();
        assert_eq!(
            gesture.pin().unwrap().query(Studs).unwrap().rows()[2]
                .id()
                .unwrap(),
            original
        );
        retire();
        gesture.adopt().unwrap();
    } else {
        let draft = if let Some(draft) = draft {
            let second = branches.create("with-z").unwrap();
            branches.merge_branch(MAIN, None, None).unwrap();
            branches.switch(MAIN).unwrap();
            branches.merge_branch(second, None, None).unwrap();
            assert_eq!(
                s.pin().unwrap().query(Studs).unwrap().rows()[2]
                    .id()
                    .unwrap(),
                original
            );
            draft
        } else {
            branches.create("plans").unwrap()
        };
        branches.switch(draft).unwrap();
        s.act::<Annotate, _>(Run::Fresh, who, None, plan)
            .and_then(Acted::executed)
            .unwrap();
        assert_eq!(
            s.pin().unwrap().query(Studs).unwrap().rows()[2]
                .id()
                .unwrap(),
            original
        );
        let source = s.pin().unwrap();
        if remove {
            assert!(!source.edge::<Note>(frame, original).unwrap());
        }
        branches.switch(MAIN).unwrap();
        retire();
        if change == Change::PickRemoval {
            branches.cherry_pick(source.commit()).unwrap();
        } else if change == Change::CrissCross {
            use worth_query_host::{LandingOutcome, Side};
            assert_eq!(branches.divergence(draft).unwrap().bases.len(), 2);
            let review = branches.review(draft).unwrap();
            let conflicts = review.field_conflicts();
            assert_eq!(conflicts.len(), 1, "{conflicts:?}");
            assert_eq!(conflicts[0].is(Member::BIAS), Some(last));
            let mut choices = review.clone();
            choices.choose(&conflicts[0], Side::Target).unwrap();
            seen.lock().unwrap().clear();
            assert!(matches!(
                branches.land(choices, None).unwrap(),
                LandingOutcome::Landed { .. }
            ));
        } else {
            branches.merge_branch(draft, None, None).unwrap();
        }
    }

    let mut steps = seen.lock().unwrap().clone();
    steps.dedup();
    // A reviewed merge can also run the probe during preview.
    let wave = [Step::Original, Step::Empty, Step::Original];
    if change == Change::CrissCross {
        assert!(steps.starts_with(&wave), "{steps:?}");
    } else {
        assert_eq!(steps, wave);
    }
    let pin = s.pin().unwrap();
    let current = pin.query(Studs).unwrap().rows()[2].id().unwrap();
    let current_name = pin.name_of(current.id()).unwrap();
    if change == Change::Note {
        assert_eq!((current, current_name), (original, None));
        assert!(pin.edge::<Note>(frame, original).unwrap());
    } else {
        assert_eq!(pin.row(current).unwrap().key.as_str(), "y");
        assert_eq!(
            (current != original, current_name),
            (true, None),
            "original {original:?}, current {current:?}"
        );
    }
}
