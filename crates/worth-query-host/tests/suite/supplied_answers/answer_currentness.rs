use super::*;

#[test]
fn undoing_the_edit_reopens_the_question_it_closed() {
    let w = World::new();
    let row = w.ask();
    w.size(9);
    closed(w.answer(row, 6));
    w.s.history().undo(&w.s.branch_head().unwrap()).unwrap();
    w.answer(row, 6).unwrap();
    assert_eq!(w.standing(row), "current 6");
}

#[test]
fn an_edit_that_wins_the_race_is_judged_when_the_answer_retries() {
    for size_moves in [true, false] {
        let w = World::new();
        let row = w.ask();
        let rival = w.home.session(w.s.principal()).unwrap();
        let attempts = Cell::new(0);
        let landed = w.act(|d| {
            attempts.set(attempts.get() + 1);
            if attempts.get() == 1 {
                // The rival lands there and back after this attempt began.
                for value in [9, 7] {
                    act_as(&rival, w.part.id(), |d| d.set(w.part, Part::NOTE, value))?;
                    if size_moves {
                        act_as(&rival, w.part.id(), |d| d.set(w.part, Part::SIZE, value))?;
                    }
                }
            }
            d.answer(row, 6)
        });
        assert_eq!(attempts.get(), 2);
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
    let moved = w.act(|d| {
        d.answer(row, 6)?;
        d.set(w.part, Part::SIZE, 8)
    });
    assert!(
        matches!(moved, Err(Error::Relational(ref e)) if matches!(**e, worth_relational::Error::AskedThenChanged)),
        "{moved:?}"
    );
    assert_eq!(w.standing(row), "open");
}

#[test]
fn the_check_refuses_with_its_typed_reason_and_a_stop_is_never_a_verdict() {
    let w = World::new();
    let row = w.ask();
    let Err(Error::AnswerRefused(refusal)) = w.answer(row, 8) else {
        panic!("expected the declared refusal")
    };
    let reason = Refused::TooLarge {
        measured: 8,
        asked: 7,
    };
    assert_eq!(refusal.reason::<Inspection>(), Some(reason));
    assert_eq!(refusal.reason::<Nominal>(), None);
    assert_eq!(w.standing(row), "open");
    let stopped = w.answer(row, ENDLESS).unwrap_err();
    assert!(matches!(stopped, Error::Exec(_)), "{stopped:?}");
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
    let absent = EntityRef::<Inspection>::keyed(SCOPE, b"never asked");
    let told = |row: EntityRef<Inspection>| {
        let error = act_as(&blind, w.part.id(), |d| d.answer(row, 6)).unwrap_err();
        assert!(matches!(error, Error::NotFound(id) if id == row.id()));
        error
            .to_string()
            .replace(&format!("{:?}", row.id()), "row")
            .replace(&row.id().to_string(), "row")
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
    let refused = act_as(&reader, w.part.id(), |d| d.answer(row, 6));
    assert!(
        matches!(refused, Err(Error::NotFound(id)) if id == row.id()),
        "{refused:?}"
    );
    let editor = principal(&w.home, "editor", super::super::fixture::EDITOR);
    let editor = w.home.session(editor).unwrap();
    act_as(&editor, row.id(), |d| d.answer(row, 6)).unwrap();
    assert_eq!(w.standing(row), "current 6");
}

#[test]
fn a_supplied_value_survives_a_crash_and_is_relied_on_until_it_retires() {
    let w = World::new();
    let row = w.ask();
    w.act(|d| match d.rely_on(row) {
        Err(Error::NotFound(id)) if id == row.id() => Ok(()),
        other => panic!("an open question answered {other:?}"),
    })
    .unwrap();
    w.answer(row, 6).unwrap();
    assert_eq!(w.act(|d| d.rely_on(row)).unwrap(), 6);
    w.size(9);
    assert!(w.act(|d| d.rely_on(row)).is_err());
    assert_eq!(w.standing(row), "retired Some(6)");
}

/// Without a check a supplied value would land unexamined, so a home whose
/// checks do not match its program refuses to open.
#[test]
fn a_home_opens_only_with_one_check_for_each_supplied_answer() {
    let open = |register: fn(HomeBuilder<Floor>) -> HomeBuilder<Floor>| {
        register(builder(&RamDisk::new(), clock())).open().map(drop)
    };
    let named = |result: Result<(), Error>| match result {
        Err(Error::Unsupported { item, .. }) => item,
        other => panic!("expected a refusal to open, not {other:?}"),
    };
    assert_eq!(named(open(|b| b)), "floor.inspection");
    assert_eq!(
        named(open(|b| b.admit_answer::<Inspection>(within))),
        "floor.clearance"
    );
    assert_eq!(
        named(open(|b| checked(b).admit_answer::<Inspection>(within))),
        "floor.inspection"
    );
    assert_eq!(
        named(open(
            |b| checked(b).admit_answer::<Nominal>(|_, _, _, _| Ok(()))
        )),
        "floor.nominal"
    );
    open(checked).unwrap();
}

#[test]
fn writing_another_part_never_authorizes_asking_about_a_read_only_part() {
    let w = World::new();
    let other = w.act(|d| d.insert(part(8))).unwrap();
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
    let ask = |subject| {
        act_as(&operator, w.part.id(), |d| {
            Ok(d.ask::<Inspection>(subject)?.row())
        })
    };
    let allowed = ask(w.part).unwrap();
    act_as(&operator, w.part.id(), |d| d.answer(allowed, 6)).unwrap();
    assert!(ask(other).is_err());
    let row = act_as(&w.s, other.id(), |d| Ok(d.ask::<Inspection>(other)?.row())).unwrap();
    assert!(act_as(&operator, w.part.id(), |d| d.answer(row, 6)).is_err());
    act_as(&w.s, other.id(), |d| d.answer(row, 6)).unwrap();
}

#[test]
fn a_keyed_ask_replays_its_receipt_after_undo_without_minting_another_row() {
    let w = World::new();
    let ask = || {
        w.s.act::<Shift, _>(
            Run::Keyed {
                key: worth_query_host::RunKey::unbounded([9; 32]),
                request: [8; 32],
            },
            w.part.id(),
            None,
            |d| Ok(d.ask::<Inspection>(w.part)?.row()),
        )
    };
    let (row, _) = ask().and_then(Acted::executed).unwrap();
    w.s.history().undo(&w.s.branch_head().unwrap()).unwrap();
    let before = w.s.branch_head().unwrap();
    assert!(matches!(ask(), Ok(Acted::Replayed { .. })));
    assert_eq!(w.s.branch_head().unwrap(), before);
    assert!(w.s.pin().unwrap().standing(row).unwrap().is_none());
}
