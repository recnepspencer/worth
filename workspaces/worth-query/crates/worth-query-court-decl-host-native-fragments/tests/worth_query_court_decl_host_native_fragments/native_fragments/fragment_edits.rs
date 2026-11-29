use super::*;
use worth_query_testkit_decl::fragment_edit_fixture::{MixedNote, MixedNoteRow, CONTENT, KEY};

#[test]
fn partial_edits_preserve_a_key_and_whole_row_writes_refuse_protected_columns() {
    let world = World::new(Mode::Named);
    let (mut candidate, _, native_target) =
        world.candidate_observing(ChangeForm::reference(), true, false);
    let target = candidate.projected_entity(&native_target).unwrap();
    candidate
        .write_optional_field(&target, CONTENT, Some(42))
        .unwrap();
    write::committed(&world, candidate, 93);
    assert_eq!(
        read_mixed_note(&world),
        MixedNoteRow {
            key: 17,
            content: Some(42)
        }
    );

    let (mut candidate, observed, _) =
        world.candidate_observing(ChangeForm::reference(), true, false);
    let mut view = world
        .application
        .fragment_candidate(&mut candidate, Fixture)
        .unwrap();
    let target = view.target(&observed).unwrap();
    let replacement = MixedNoteRow {
        key: 17,
        content: Some(99),
    };
    assert!(matches!(
        work(|work| view.write(&target, MixedNote, &replacement, work)),
        Err(FragmentDenial::ReadOnly { path }) if path.ends_with(".key")
    ));
    let refused = EntityEdit::new()
        .field(CONTENT, FieldEdit::Set(99))
        .unwrap()
        .field(KEY, FieldEdit::Set(19))
        .unwrap();
    assert!(matches!(
        view.apply_edit(&target, MixedNote, refused),
        Err(FragmentDenial::ReadOnly { path }) if path.ends_with(".key")
    ));
    let edit = EntityEdit::new()
        .field(KEY, FieldEdit::Keep)
        .unwrap()
        .field(CONTENT, FieldEdit::Set(73))
        .unwrap();
    view.apply_edit(&target, MixedNote, edit).unwrap();
    write::committed(&world, candidate, 94);
    assert_eq!(
        read_mixed_note(&world),
        MixedNoteRow {
            key: 17,
            content: Some(73)
        }
    );

    let (mut candidate, observed, _) =
        world.candidate_observing(ChangeForm::reference(), true, false);
    let mut view = world
        .application
        .fragment_candidate(&mut candidate, Fixture)
        .unwrap();
    let target = view.target(&observed).unwrap();
    let edit = EntityEdit::new().field(CONTENT, FieldEdit::Clear).unwrap();
    view.apply_edit(&target, MixedNote, edit).unwrap();
    write::committed(&world, candidate, 95);
    assert_eq!(
        read_mixed_note(&world),
        MixedNoteRow {
            key: 17,
            content: None
        }
    );
}

fn read_mixed_note(world: &World) -> MixedNoteRow {
    world
        .application
        .with_host_advancement(|phase| {
            world
                .invariant
                .project_operation::<ChangeForm, _>(
                    &phase,
                    |reader| {
                        let mut view = reader.fragment(Fixture).unwrap();
                        let item = view
                            .resolve(
                                record_field(Fixture, Item, ItemIdentity, "id")
                                    .resolve()
                                    .unwrap(),
                                11u64,
                            )
                            .unwrap();
                        work(|work| view.read(&item, MixedNote, work))
                            .unwrap()
                            .unwrap()
                    },
                    SystemAllocation,
                )
                .unwrap()
                .into_output()
        })
        .unwrap()
}

#[test]
fn initializing_a_second_exclusive_case_refuses_before_publication() {
    let world = World::new(Mode::Named);
    let (mut candidate, _) = world.candidate(ChangeForm::reference());
    let target = candidate
        .create_entity(
            entity(Fixture, Item),
            WorthQueryApplicationEntityKey::new("exclusive-init").unwrap(),
        )
        .unwrap();
    candidate
        .initialize_field(
            &target,
            select_field(Fixture, Item, Measured, "components[0]"),
            17u64,
        )
        .unwrap();
    candidate
        .initialize_field(
            &target,
            select_field(Fixture, Item, Measured, "components[1]"),
            23u64,
        )
        .unwrap();
    let denial = candidate
        .initialize_field(
            &target,
            select_field(Fixture, Item, Named, "text"),
            "second case".to_owned(),
        )
        .unwrap_err();
    assert_eq!(
        denial.kind(),
        WorthQueryApplicationAttemptDenialKind::ConflictingEffectStep
    );
    assert!(denial
        .subject()
        .ends_with("requires an atomic case transition"));
}
