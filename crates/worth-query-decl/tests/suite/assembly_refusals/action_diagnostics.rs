use super::*;

#[test]
fn assembly_refuses_action_references_and_one_of_group_names_it_cannot_resolve() {
    const DANGLING: ActionDecl = ActionDecl::new("refuse.dangling", 1)
        .fields(&[FieldDecl::of::<EntityRef<Pin>>("pin")])
        .writes(&[ActionWrite::Row("refuse.task")]);
    const ACTION: ProgramParts = ProgramParts {
        entities: TASKS,
        actions: &[DANGLING],
        ..ProgramParts::EMPTY
    };
    assert!(
        matches!(refusal(&ACTION), Error::Undeclared { by, missing, .. } if by == "refuse.dangling" && missing == "refuse.pin")
    );
    const STATES: &[OneOfDecl] = &[
        OneOfDecl::new("state", &["refuse.active", "refuse.idle"]),
        OneOfDecl::new("state", &["refuse.loose", "refuse.active"]),
    ];
    const TWICE: EntityDecl =
        EntityDecl::new("refuse.lane", Lane::ENTITY.table(), 1, RowScope::Branch)
            .fields(Lane::FIELDS)
            .one_of(STATES);
    const RECORDS: &[worth_query_decl::RecordDecl] = &[Active::RECORD, Idle::RECORD, Loose::RECORD];
    const DUPLICATE: ProgramParts = ProgramParts {
        entities: &[TWICE],
        records: RECORDS,
        ..ProgramParts::EMPTY
    };
    refused_as(
        &DUPLICATE,
        "refuse.lane",
        "the one_of group `state` is declared twice",
    );
    const UNNAMED: EntityDecl =
        EntityDecl::new("refuse.lane", Lane::ENTITY.table(), 1, RowScope::Branch)
            .fields(Lane::FIELDS)
            .one_of(&[OneOfDecl::new("", &["refuse.active", "refuse.idle"])]);
    const NAMELESS: ProgramParts = ProgramParts {
        entities: &[UNNAMED],
        records: RECORDS,
        ..ProgramParts::EMPTY
    };
    assert!(matches!(refusal(&NAMELESS), Error::InvalidName { name } if name.is_empty()));
}

#[test]
fn declaration_refusals_stay_small_enough_to_return_by_value() {
    let size = std::mem::size_of::<worth_query_decl::Error>();
    assert!(
        size <= 64,
        "worth_query_decl::Error is {size} bytes; box large payloads"
    );
}
