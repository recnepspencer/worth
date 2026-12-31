use super::super::super::super::fixture::{grant, EDITED_ELSEWHERE};
use super::*;
use crate::suite::fixture::SCOPE;
use worth_query_decl::{Ability, Timestamp};
use worth_query_host::{GrantTarget, SnapshotRead};
use worth_query_open::{Clock, ManualClock};
use worth_query_ops::OpsCommittedExt;

#[test]
fn a_hidden_closer_key_is_absent_from_successor_answers_and_publication_conflicts() {
    for hidden in [false, true] {
        let home = ledger(&RamDisk::new());
        let author = principal(&home, "author", EDITOR);
        let scope = EDITED_ELSEWHERE[0];
        grant(&home, ("other", author), EDITOR, GrantTarget::Scope(scope));
        let ((book, visible, other), _) = home
            .session(author)
            .unwrap()
            .act(Run::fresh(author, Change {}), |d, _| {
                let book = d.insert(Book { label: 1 })?;
                let visible = d.insert_owned(book, event(1, 6))?;
                let private = d.in_scope(scope).insert(Book { label: 2 })?;
                let other = d.insert_owned(private, event(2, if hidden { 3 } else { 8 }))?;
                Ok((book, visible, other))
            })
            .and_then(Acted::executed)
            .unwrap();
        let reader = principal(&home, "reader", &[Ability::Read, Ability::Write]);
        let editor = home.session(reader).unwrap();
        let query = worth_query_ops::OrderedProbe::succ(key(0, 0));
        let hits = editor
            .pin()
            .unwrap()
            .probe::<Position>(query.clone())
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id().unwrap(), visible);
        let mut runs = 0;
        let (_, commit) = editor
            .act(Run::fresh(reader, Change {}), |d, _| {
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
                runs += 1;
                if runs == 1 {
                    home.session(author)?
                        .act(Run::fresh(author, Change {}), |r, _| {
                            r.set(other, Entry::END, if hidden { 4 } else { 9 })
                        })?
                        .executed()?;
                }
                d.set(book, Book::LABEL, 7)
            })
            .and_then(Acted::executed)
            .unwrap();
        assert_eq!((commit.attempts(), runs), (1, 1));
    }
}

#[test]
fn a_racing_insert_fences_the_predecessor_gap_left_by_the_accepted_prefix() {
    for (parameter, expected) in [(3, vec![6]), (8, vec![6, 8])] {
        let home = ledger(&RamDisk::new());
        let who = principal(&home, "writer", EDITOR);
        let editor = home.session(who).unwrap();
        let ((book, prior), _) = editor
            .act(Run::fresh(who, Change {}), |d, _| {
                let book = d.insert(Book { label: 1 })?;
                let prior = d.insert_owned(book, event(1, 2))?;
                Ok((book, prior))
            })
            .and_then(Acted::executed)
            .unwrap();
        let mut answers = Vec::new();
        let (_, commit) = editor
            .act(Run::fresh(who, Change {}), |d, _| {
                // The opening predecessor is 2. The earlier stage narrows the gap to [6,10).
                d.edit_ordered(
                    &[false, true],
                    |v, &read| {
                        if !read {
                            return Ok::<_, Error>(None);
                        }
                        let hits = v.probe_owned::<Position>(
                            book,
                            worth_query_ops::OrderedProbe::pred(key(10, 0)),
                        )?;
                        Ok(Some(hits[0].view()?.end))
                    },
                    |stage, hit| {
                        if let Some(n) = hit {
                            answers.push(n)
                        } else {
                            stage.set(prior, Entry::END, 6)?;
                        }
                        Ok(())
                    },
                )?;
                if answers.len() == 1 {
                    home.session(who)?
                        .act(Run::fresh(who, Change {}), |r, _| {
                            r.insert_owned(book, event(3, parameter))
                        })?
                        .executed()?;
                }
                // Changing the parent would separately fence all its child links.
                Ok(())
            })
            .and_then(Acted::executed)
            .unwrap();
        assert_eq!(answers, expected);
        assert_eq!(usize::from(commit.attempts()), expected.len());
    }
}

#[test]
fn a_withheld_ordered_field_neither_wins_nor_wakes_a_speculative_reader() {
    let home = ledger(&RamDisk::new());
    let author = principal(&home, "author", EDITOR);
    let (id, _) = home
        .session(author)
        .unwrap()
        .act(Run::fresh(author, Change {}), |d, _| {
            let book = d.insert(Book { label: 1 })?;
            d.insert_owned(book, event(1, 6))
        })
        .and_then(Acted::executed)
        .unwrap();
    let reader = principal(&home, "reader", &[Ability::Read, Ability::Write]);
    let editor = home.session(reader).unwrap();
    let query = worth_query_ops::OrderedProbe::pred(25);
    assert!(editor
        .pin()
        .unwrap()
        .probe::<ByNote>(query.clone())
        .unwrap()
        .is_empty());
    let calls = AtomicUsize::new(0);
    editor
        .act(Run::fresh(reader, Change {}), |d, _| {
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
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(calls.load(Ordering::Relaxed), 1);
}

#[test]
fn a_grant_made_after_opening_changes_no_answer_until_the_next_attempt() {
    let home = ledger(&RamDisk::new());
    let author = principal(&home, "author", EDITOR);
    let (id, _) = home
        .session(author)
        .unwrap()
        .act(Run::fresh(author, Change {}), |d, _| {
            let book = d.insert(Book { label: 1 })?;
            d.insert_owned(book, event(1, 6))
        })
        .and_then(Acted::executed)
        .unwrap();
    let reader = principal(&home, "reader", &[Ability::Read, Ability::Write]);
    let query = worth_query_ops::OrderedProbe::pred(25);
    let mut attempts = Vec::new();
    home.session(reader)
        .unwrap()
        .act(Run::fresh(reader, Change {}), |d, _| {
            if attempts.is_empty() {
                let everywhere = GrantTarget::Scope(SCOPE);
                grant(&home, ("reader sees", reader), EDITOR, everywhere);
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
            attempts.push((calls.into_inner(), found));
            Ok(())
        })
        .and_then(Acted::executed)
        .unwrap();
    // The row stays withheld from the attempt that opened before the grant,
    // so moving it reruns nothing. The next attempt sees it move.
    assert_eq!(attempts, [(1, 0), (2, 1)]);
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

enum Activation {
    Immediate,
    AtSeal,
    DuringPublication,
}

struct GrantClock {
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

fn reveal(posting: bool, activation: Activation) {
    use worth_query_decl::Rights;
    use worth_query_host::Grant;
    let time = std::sync::Arc::new(GrantClock {
        clock: ManualClock::new(Timestamp::from_unix_micros(100)),
        remaining: AtomicUsize::new(0),
    });
    let config = HomeConfig::new(HOME, time.clone(), CursorKey::new([7; 32]));
    let home = worth_query_open::HomeBuilder::<Ledger>::new(RamMedia::new(&RamDisk::new()), config)
        .open()
        .unwrap()
        .0;
    let author = principal(&home, "author", EDITOR);
    let scope = EDITED_ELSEWHERE[0];
    grant(
        &home,
        ("private", author),
        EDITOR,
        GrantTarget::Scope(scope),
    );
    let (book, _) = home
        .session(author)
        .unwrap()
        .act(Run::fresh(author, Change {}), |d, _| {
            let book = d.insert(Book { label: 1 })?;
            let private = d.in_scope(scope).insert(Book { label: 2 })?;
            d.insert_owned(private, event(1, 3))?;
            Ok(book)
        })
        .and_then(Acted::executed)
        .unwrap();
    let reader = principal(&home, "reader", &[Ability::Read, Ability::Write]);
    let mut seen = Vec::new();
    let (_, commit) = home
        .session(reader)
        .unwrap()
        .act(Run::fresh(reader, Change {}), |d, _| {
            d.edit_ordered(
                &[()],
                |v, _| {
                    Ok::<_, Error>(if posting {
                        v.probe::<ByTag>(worth_query_ops::SetProbe::Exact(1))?.len()
                    } else {
                        v.probe::<Position>(worth_query_ops::OrderedProbe::succ(key(0, 0)))?
                            .len()
                    })
                },
                |_, n| {
                    seen.push(n);
                    Ok(())
                },
            )?;
            if seen.len() == 1 {
                let mut reveal = Grant::allow(
                    worth_query_host::grant_named(b"reveal"),
                    reader,
                    Rights::of(&[Ability::Read]),
                    GrantTarget::Scope(scope),
                );
                if !matches!(activation, Activation::Immediate) {
                    reveal = reveal.starting_at(Timestamp::from_unix_micros(105));
                }
                home.govern(|tx| tx.grant(&reveal)).unwrap();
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
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(seen, [0, 1]);
    assert_eq!(commit.attempts(), 2);
}
