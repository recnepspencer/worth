use super::super::super::super::fixture::{grant, EDITED_ELSEWHERE};
use super::*;
use crate::suite::fixture::SCOPE;
use worth_query_decl::{Ability, Rights, Timestamp};
use worth_query_host::{Grant, GrantTarget};
use worth_query_open::{Clock, ManualClock};
use worth_query_ops::OpsCommittedExt;

#[derive(Copy, Clone, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "ledger.activation")]
#[repr(u8)]
pub enum Activation {
    Immediate = 1,
    AtSeal = 2,
    DuringPublication = 3,
}

pub struct GrantClock {
    clock: ManualClock,
    remaining: AtomicUsize,
}

impl Clock for GrantClock {
    fn monotonic(&self) -> worth_value::MonotonicInstant {
        self.clock.monotonic()
    }
    fn wall(&self) -> Result<Timestamp, worth_value::Error> {
        if self
            .remaining
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            == Ok(1)
        {
            self.clock.advance(std::time::Duration::from_micros(10))?;
        }
        self.clock.wall()
    }
}

#[worth_query_host::action(
    name = "ledger.hidden_closer_step",
    writes(Book),
    reads(Entry),
    probes(Position),
    with = LedgerHooks
)]
pub fn hidden_closer_step(
    d: &mut Draft<'_, Ledger, HiddenCloserStep>,
    hooks: &LedgerHooks,
    book: EntityRef<Book>,
    visible: EntityRef<Entry>,
    other: EntityRef<Entry>,
    hidden: bool,
) -> Result<(), Error> {
    let query = worth_query_host::OrderedProbe::succ(key(0, 0));
    d.edit_ordered(
        &[()],
        |v, _| {
            let hits = v.probe::<Position>(query.clone())?;
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].id()?, visible);
            Ok::<_, Error>(())
        },
        |_, ()| Ok(()),
    )?;
    let mut runs = hooks.runs.lock().unwrap();
    *runs += 1;
    let first = *runs == 1;
    drop(runs);
    if first {
        hooks
            .home
            .get()
            .unwrap()
            .session(*hooks.author.get().unwrap())?
            .act(Run::fresh(Change::ops([RecordOp::SetEntryEnd {
                entry: other,
                end: if hidden { 4 } else { 9 },
            }])))?
            .executed()?;
    }
    d.set(book, Book::LABEL, 7)
}

#[worth_query_host::action(
    name = "ledger.racing_insert_gap_step",
    writes(Entry),
    probes(Position),
    with = LedgerHooks
)]
pub fn racing_insert_gap_step(
    d: &mut Draft<'_, Ledger, RacingInsertGapStep>,
    hooks: &LedgerHooks,
    book: EntityRef<Book>,
    prior: EntityRef<Entry>,
    parameter: i64,
) -> Result<(), Error> {
    let answers = Arc::clone(&hooks.answers);
    // The opening predecessor is 2. The earlier stage narrows the gap to [6,10).
    d.edit_ordered(
        &[false, true],
        |v, &read| {
            if !read {
                return Ok::<_, Error>(None);
            }
            let hits =
                v.probe_owned::<Position>(book, worth_query_host::OrderedProbe::pred(key(10, 0)))?;
            Ok(Some(hits[0].view()?.end))
        },
        |stage, hit| {
            if let Some(n) = hit {
                answers.lock().unwrap().push(n);
            } else {
                stage.set(prior, Entry::END, 6)?;
            }
            Ok(())
        },
    )?;
    if hooks.answers.lock().unwrap().len() == 1 {
        hooks
            .home
            .get()
            .unwrap()
            .session(*hooks.author.get().unwrap())?
            .act(Run::fresh(Change::ops([entry_op(
                book,
                event(3, parameter),
            )])))?
            .executed()?;
    }
    // Changing the parent would separately fence all its child links.
    Ok(())
}

#[worth_query_host::action(
    name = "ledger.withheld_note_step",
    writes(Entry),
    probes(ByNote),
    with = LedgerHooks
)]
pub fn withheld_note_step(
    d: &mut Draft<'_, Ledger, WithheldNoteStep>,
    hooks: &LedgerHooks,
    id: EntityRef<Entry>,
) -> Result<(), Error> {
    let query = worth_query_host::OrderedProbe::pred(25);
    let calls = Arc::clone(&hooks.calls);
    d.edit_ordered(
        &[false, true],
        |v, &read| {
            if read {
                calls.fetch_add(1, Ordering::Relaxed);
                assert!(v.probe::<ByNote>(query.clone())?.is_empty());
            }
            Ok::<_, Error>(read)
        },
        |stage, read| {
            if !read {
                stage.set(id, Entry::NOTE, 22)?;
            }
            Ok(())
        },
    )
}

#[worth_query_host::action(
    name = "ledger.grant_after_open_step",
    writes(Entry),
    probes(ByNote),
    with = LedgerHooks
)]
pub fn grant_after_open_step(
    d: &mut Draft<'_, Ledger, GrantAfterOpenStep>,
    hooks: &LedgerHooks,
    id: EntityRef<Entry>,
) -> Result<(), Error> {
    let query = worth_query_host::OrderedProbe::pred(25);
    if hooks.attempts.lock().unwrap().is_empty() {
        let everywhere = GrantTarget::Scope(SCOPE);
        grant(
            hooks.home.get().unwrap(),
            ("reader sees", *hooks.reader.get().unwrap()),
            EDITOR,
            everywhere,
        );
    }
    let calls = AtomicUsize::new(0);
    let mut found = 0;
    d.edit_ordered(
        &[false, true],
        |v, &read| {
            if !read {
                return Ok(None);
            }
            calls.fetch_add(1, Ordering::Relaxed);
            Ok::<_, Error>(Some(v.probe::<ByNote>(query.clone())?.len()))
        },
        |stage, answer| {
            match answer {
                Some(count) => found = count,
                None => stage.set(id, Entry::NOTE, 22)?,
            }
            Ok(())
        },
    )?;
    hooks
        .attempts
        .lock()
        .unwrap()
        .push((calls.into_inner(), found));
    Ok(())
}

#[worth_query_host::action(
    name = "ledger.reveal_step",
    writes(Book),
    reads(Entry),
    probes(ByTag, Position),
    with = LedgerHooks
)]
pub fn reveal_step(
    d: &mut Draft<'_, Ledger, RevealStep>,
    hooks: &LedgerHooks,
    book: EntityRef<Book>,
    scope: ScopeKey,
    posting: bool,
    activation: Activation,
) -> Result<(), Error> {
    let seen = Arc::clone(&hooks.seen);
    d.edit_ordered(
        &[()],
        |v, _| {
            Ok::<_, Error>(if posting {
                v.probe::<ByTag>(worth_query_host::SetProbe::Exact(1))?
                    .len()
            } else {
                v.probe::<Position>(worth_query_host::OrderedProbe::succ(key(0, 0)))?
                    .len()
            })
        },
        |_, n| {
            seen.lock().unwrap().push(n);
            Ok(())
        },
    )?;
    if hooks.seen.lock().unwrap().len() == 1 {
        let mut reveal = Grant::allow(
            worth_query_host::grant_named(b"reveal"),
            *hooks.reader.get().unwrap(),
            Rights::of(&[Ability::Read]),
            GrantTarget::Scope(scope),
        );
        if !matches!(activation, Activation::Immediate) {
            reveal = reveal.starting_at(Timestamp::from_unix_micros(105));
        }
        hooks
            .home
            .get()
            .unwrap()
            .govern(|tx| tx.grant(&reveal))
            .unwrap();
        let time = hooks.grant_clock.get().unwrap();
        match activation {
            Activation::Immediate => {}
            Activation::AtSeal => time
                .clock
                .advance(std::time::Duration::from_micros(10))
                .unwrap(),
            // Account, seal and initial probe admission still see the
            // hidden row. Cross the boundary when dating the delta.
            Activation::DuringPublication => time.remaining.store(4, Ordering::SeqCst),
        }
    }
    d.set(book, Book::LABEL, 2)
}

#[test]
fn a_hidden_closer_key_is_absent_from_successor_answers_and_publication_conflicts() {
    for hidden in [false, true] {
        let hooks = LedgerHooks::default();
        let home = ledger_with_hooks(&RamDisk::new(), hooks.clone());
        let author = principal(&home, "author", EDITOR);
        let _ = hooks.author.set(author);
        let scope = EDITED_ELSEWHERE[0];
        grant(&home, ("other", author), EDITOR, GrantTarget::Scope(scope));
        let (seeded, _) = home
            .session(author)
            .unwrap()
            .act(Run::fresh(Change::ops([
                RecordOp::InsertBook { label: 1 },
                entry_on_last_op(event(1, 6)),
                RecordOp::InScope { scope },
                RecordOp::InsertBook { label: 2 },
                entry_on_last_op(event(2, if hidden { 3 } else { 8 })),
            ])))
            .and_then(Acted::executed)
            .unwrap();
        let (book, visible, other) = (seeded.books[0], seeded.entries[0], seeded.entries[1]);
        let reader = principal(&home, "reader", &[Ability::Read, Ability::Write]);
        let editor = home.session(reader).unwrap();
        let query = worth_query_host::OrderedProbe::succ(key(0, 0));
        let hits = editor
            .pin()
            .unwrap()
            .probe::<Position>(query.clone())
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id().unwrap(), visible);
        let (_, commit) = editor
            .act(Run::fresh(HiddenCloserStep {
                book,
                visible,
                other,
                hidden,
            }))
            .and_then(Acted::executed)
            .unwrap();
        assert_eq!((commit.attempts(), *hooks.runs.lock().unwrap()), (1, 1));
    }
}

#[test]
fn a_racing_insert_fences_the_predecessor_gap_left_by_the_accepted_prefix() {
    for (parameter, expected) in [(3, vec![6]), (8, vec![6, 8])] {
        let hooks = LedgerHooks::default();
        let home = ledger_with_hooks(&RamDisk::new(), hooks.clone());
        let who = principal(&home, "writer", EDITOR);
        let _ = hooks.author.set(who);
        let editor = home.session(who).unwrap();
        let (seeded, _) = editor
            .act(Run::fresh(Change::ops([
                RecordOp::InsertBook { label: 1 },
                entry_on_last_op(event(1, 2)),
            ])))
            .and_then(Acted::executed)
            .unwrap();
        let (book, prior) = (seeded.books[0], seeded.entries[0]);
        let (_, commit) = editor
            .act(Run::fresh(RacingInsertGapStep {
                book,
                prior,
                parameter,
            }))
            .and_then(Acted::executed)
            .unwrap();
        assert_eq!(*hooks.answers.lock().unwrap(), expected);
        assert_eq!(usize::from(commit.attempts()), expected.len());
    }
}

#[test]
fn a_withheld_ordered_field_neither_wins_nor_wakes_a_speculative_reader() {
    let hooks = LedgerHooks::default();
    let home = ledger_with_hooks(&RamDisk::new(), hooks.clone());
    let author = principal(&home, "author", EDITOR);
    let (seeded, _) = home
        .session(author)
        .unwrap()
        .act(Run::fresh(Change::ops([
            RecordOp::InsertBook { label: 1 },
            entry_on_last_op(event(1, 6)),
        ])))
        .and_then(Acted::executed)
        .unwrap();
    let id = seeded.entries[0];
    let reader = principal(&home, "reader", &[Ability::Read, Ability::Write]);
    let editor = home.session(reader).unwrap();
    let query = worth_query_host::OrderedProbe::pred(25);
    assert!(editor
        .pin()
        .unwrap()
        .probe::<ByNote>(query)
        .unwrap()
        .is_empty());
    editor
        .act(Run::fresh(WithheldNoteStep { id }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(hooks.calls.load(Ordering::Relaxed), 1);
}

#[test]
fn a_grant_made_after_opening_changes_no_answer_until_the_next_attempt() {
    let hooks = LedgerHooks::default();
    let home = ledger_with_hooks(&RamDisk::new(), hooks.clone());
    let author = principal(&home, "author", EDITOR);
    let (seeded, _) = home
        .session(author)
        .unwrap()
        .act(Run::fresh(Change::ops([
            RecordOp::InsertBook { label: 1 },
            entry_on_last_op(event(1, 6)),
        ])))
        .and_then(Acted::executed)
        .unwrap();
    let id = seeded.entries[0];
    let reader = principal(&home, "reader", &[Ability::Read, Ability::Write]);
    let _ = hooks.reader.set(reader);
    home.session(reader)
        .unwrap()
        .act(Run::fresh(GrantAfterOpenStep { id }))
        .and_then(Acted::executed)
        .unwrap();
    // The row stays withheld from the attempt that opened before the grant,
    // so moving it reruns nothing. The next attempt sees it move.
    assert_eq!(*hooks.attempts.lock().unwrap(), [(1, 0), (2, 1)]);
}

#[test]
fn a_grant_revealing_the_successor_invalidates_an_empty_gap_without_a_branch_write() {
    reveal(false, Activation::Immediate);
}

#[test]
fn a_new_grant_active_at_seal_reveals_the_successor() {
    reveal(false, Activation::AtSeal);
}

#[test]
fn a_grant_revealing_a_posting_invalidates_an_empty_selection_without_a_branch_write() {
    reveal(true, Activation::Immediate);
    reveal(true, Activation::AtSeal);
}

#[test]
fn a_new_grant_starting_after_seal_fences_both_selections_and_gaps() {
    for posting in [true, false] {
        reveal(posting, Activation::DuringPublication);
    }
}

fn reveal(posting: bool, activation: Activation) {
    let time = std::sync::Arc::new(GrantClock {
        clock: ManualClock::new(Timestamp::from_unix_micros(100)),
        remaining: AtomicUsize::new(0),
    });
    let hooks = LedgerHooks::default();
    let _ = hooks.grant_clock.set(time.clone());
    let config = HomeConfig::new(HOME, time, CursorKey::new([7; 32]));
    let home = worth_query_open::HomeBuilder::<Ledger>::new(RamMedia::new(&RamDisk::new()), config)
        .provide(hooks.clone())
        .open()
        .unwrap()
        .0;
    let _ = hooks.home.set(home.clone());
    let author = principal(&home, "author", EDITOR);
    let scope = EDITED_ELSEWHERE[0];
    grant(
        &home,
        ("private", author),
        EDITOR,
        GrantTarget::Scope(scope),
    );
    let (seeded, _) = home
        .session(author)
        .unwrap()
        .act(Run::fresh(Change::ops([
            RecordOp::InsertBook { label: 1 },
            RecordOp::InScope { scope },
            RecordOp::InsertBook { label: 2 },
            entry_on_last_op(event(1, 3)),
        ])))
        .and_then(Acted::executed)
        .unwrap();
    let book = seeded.books[0];
    let reader = principal(&home, "reader", &[Ability::Read, Ability::Write]);
    let _ = hooks.reader.set(reader);
    let (_, commit) = home
        .session(reader)
        .unwrap()
        .act(Run::fresh(RevealStep {
            book,
            scope,
            posting,
            activation,
        }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(*hooks.seen.lock().unwrap(), [0, 1]);
    assert_eq!(commit.attempts(), 2);
}
