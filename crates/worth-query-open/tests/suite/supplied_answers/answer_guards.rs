use super::*;

#[test]
fn an_edit_that_wins_the_race_is_judged_when_the_answer_retries() {
    for size_moves in [true, false] {
        let w = World::new();
        let row = w.ask();
        *w.race.on_first.lock().unwrap() =
            Some((w.home.clone(), w.s.principal(), w.part, size_moves));
        let landed = act(
            &w.s,
            AnswerInspection {
                row,
                value: 6,
                trigger_race: true,
            },
        );
        assert_eq!(w.race.attempts.load(Ordering::SeqCst), 2);
        if size_moves {
            closed(landed);
            assert_eq!(w.standing(row), "retired None");
        } else {
            landed.unwrap();
            assert_eq!(w.standing(row), "current 6");
        }
    }
}

#[test]
fn a_draft_cannot_move_what_the_question_read_as_it_answers() {
    let w = World::new();
    let row = w.ask();
    let moved = act(
        &w.s,
        AnswerAndMove {
            row,
            part: w.part,
            value: 6,
            new_size: 8,
        },
    );
    assert!(
        matches!(moved, Err(ref __e) if __e.code() == "REL_ASKED_THEN_CHANGED"),
        "{moved:?}"
    );
    assert_eq!(w.standing(row), "open");
}

#[test]
fn the_check_refuses_with_its_typed_reason_and_a_stop_is_never_a_verdict() {
    let w = World::new();
    let row = w.ask();
    let Err(ref refusal) = w.answer(row, 8) else {
        panic!("expected the declared refusal")
    };
    assert_eq!(
        refusal.category(),
        worth_query_host::ErrorKind::AnswerRefusal
    );
    let reason = Refused::TooLarge {
        measured: 8,
        asked: 7,
    };
    assert_eq!(refusal.answer_refusal::<Inspection>(), Some(reason));
    assert_eq!(refusal.answer_refusal::<Nominal>(), None);
    assert_eq!(w.standing(row), "open");
    let stopped = w.answer(row, ENDLESS).unwrap_err();
    assert!(
        matches!(stopped, ref e if e.code() == "HOST_EXECUTION_STOPPED"),
        "{stopped:?}"
    );
    assert_eq!(w.standing(row), "open");
    w.answer(row, 7).unwrap();
}

#[test]
fn the_clock_closes_a_question_that_expired_without_a_commit() {
    let w = World::new();
    let (row, late) = (w.ask(), w.ask());
    w.answer(row, 6).unwrap();
    w.time.advance(std::time::Duration::from_secs(89)).unwrap();
    closed(w.answer(late, 6));
}

/// An answerer needs to see all the question read and to write its subject.
/// One who may not see it cannot tell the row from one never asked.
#[test]
fn only_a_writer_who_sees_everything_the_question_read_can_answer() {
    let w = World::new();
    let row = w.ask();
    let blind = principal(&w.home, "blind", &[Ability::Read, Ability::Write]);
    let blind = w.home.session(blind).unwrap();
    let absent =
        EntityRef::<Inspection>::new(EntityId::new(row.id().table(), row.id().slot() ^ 1, 0))
            .unwrap();
    let told = |row: EntityRef<Inspection>| {
        let error = act(
            &blind,
            AnswerInspection {
                row,
                value: 6,
                trigger_race: false,
            },
        )
        .unwrap_err();
        assert!(matches!(error, ref __e if __e.not_found() == Some(row.id())));
        error
            .to_string()
            .replace(&format!("{:?}", row.id()), "row")
            .replace(&row.id().diagnostic().to_string(), "row")
    };
    assert_eq!(told(row), told(absent));
    let reader = principal(&w.home, "reader", VIEWER);
    grant(
        &w.home,
        ("reader sees sizes", reader),
        &[Ability::Read, Ability::ReadSensitive],
        GrantTarget::Scope(SCOPE),
    );
    let reader = w.home.session(reader).unwrap();
    assert_eq!(standing(&reader, row), "open");
    let refused = act(
        &reader,
        AnswerInspection {
            row,
            value: 6,
            trigger_race: false,
        },
    );
    assert!(
        matches!(refused, Err(ref __e) if __e.not_found() == Some(row.id())),
        "{refused:?}"
    );
    let editor = principal(&w.home, "editor", super::super::fixture::EDITOR);
    let editor = w.home.session(editor).unwrap();
    act(
        &editor,
        AnswerInspection {
            row,
            value: 6,
            trigger_race: false,
        },
    )
    .unwrap();
    assert_eq!(w.standing(row), "current 6");
}

#[test]
fn a_supplied_value_survives_a_crash_and_is_relied_on_until_it_retires() {
    let w = World::new();
    let row = w.ask();
    match act(&w.s, RelyInspection { row }) {
        Err(ref __e) if __e.not_found() == Some(row.id()) => {}
        other => panic!("an open question answered {other:?}"),
    }
    w.answer(row, 6).unwrap();
    assert_eq!(act(&w.s, RelyInspection { row }).unwrap(), 6);
    w.size(9);
    assert!(act(&w.s, RelyInspection { row }).is_err());
    assert_eq!(w.standing(row), "retired Some(6)");
}

/// Without a check a supplied value would land unexamined, so a home whose
/// checks do not match its program refuses to open.
#[test]
fn a_home_opens_only_with_one_check_for_each_supplied_answer() {
    let open = |register: fn(HomeBuilder<Floor>) -> HomeBuilder<Floor>| {
        register(builder(&RamDisk::new(), clock(), FloorRace::default()))
            .open()
            .map(drop)
    };
    let named =
        |result: Result<(), Error>| match result.map_err(worth_query_runtime::error_into_inner) {
            Err(worth_query_runtime::ErrorInner::Unsupported { item, .. }) => item,
            other => panic!("expected a refusal to open, not {other:?}"),
        };
    assert_eq!(named(open(|b| b)), "floor.inspection");
    assert_eq!(
        named(open(|b| b.bind_answer_check::<Inspection>(within))),
        "floor.clearance"
    );
    assert_eq!(
        named(open(|b| checked(b).bind_answer_check::<Inspection>(within))),
        "floor.inspection"
    );
    assert_eq!(
        named(open(
            |b| checked(b).bind_answer_check::<Nominal>(|_, _, _, _| Ok(()))
        )),
        "floor.nominal"
    );
    open(checked).unwrap();
}

#[test]
fn writing_another_part_never_authorizes_asking_about_a_read_only_part() {
    let w = World::new();
    let other = act(&w.s, ActNew { size: 8 }).unwrap();
    let reader = principal(&w.home, "operator", VIEWER);
    grant(
        &w.home,
        ("operator commits", reader),
        &[Ability::Commit],
        GrantTarget::Branch(worth_query_host::MAIN),
    );
    grant(
        &w.home,
        ("inspect sizes", reader),
        &[Ability::Read, Ability::ReadSensitive],
        GrantTarget::Scope(SCOPE),
    );
    grant(
        &w.home,
        ("edit one", reader),
        &[Ability::Write],
        GrantTarget::Entity(w.part.id()),
    );
    let operator = w.home.session(reader).unwrap();
    let ask = |subject| act(&operator, AskInspection { part: subject });
    let allowed = ask(w.part).unwrap();
    act(
        &operator,
        AnswerInspection {
            row: allowed,
            value: 6,
            trigger_race: false,
        },
    )
    .unwrap();
    assert!(ask(other).is_err());
    let row = act(&w.s, AskInspection { part: other }).unwrap();
    assert!(act(
        &operator,
        AnswerInspection {
            row,
            value: 6,
            trigger_race: false,
        },
    )
    .is_err());
    act(
        &w.s,
        AnswerInspection {
            row,
            value: 6,
            trigger_race: false,
        },
    )
    .unwrap();
}

#[test]
fn a_keyed_ask_replays_its_receipt_after_undo_without_minting_another_row() {
    let w = World::new();
    let ask =
        || {
            w.s.act(Run::fresh(AskInspection { part: w.part }).with_request_key(
                worth_query_host::RunKey::unbounded([9; 32]).with_request([8; 32]),
            ))
        };
    let (row, _) = ask().and_then(Acted::executed).unwrap();
    w.s.history().undo(&w.s.branch_head().unwrap()).unwrap();
    let before = w.s.branch_head().unwrap();
    assert!(matches!(ask(), Ok(Acted::Replayed { .. })));
    assert_eq!(w.s.branch_head().unwrap(), before);
    assert!(w.s.pin().unwrap().standing(row).unwrap().is_none());
}
