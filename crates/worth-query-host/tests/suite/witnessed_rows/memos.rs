//! A memoized answer stands only while each witness it was read from may
//! still be read, though neither the pin nor the reader's posture moved.

use worth_query_host::{Confined, Reading};

use super::*;
use crate::suite::fixture::{observed, Memo};

const EVERYWHERE: [ScopeKey; 4] = [OWNERS[0], OWNERS[1], OWNERS[2], APART];

pub(super) fn all() -> Reading<'static> {
    Reading::whole_tables(b"clashes").with_queries()
}

pub(super) fn count(reads: &Confined<'_, Yard>) -> Result<u64, Error> {
    Ok(reads.query_all(Clashes)?.len() as u64)
}

pub(super) fn counted(world: &World, pin: &PinnedSnapshot<Yard>) -> (u64, Memo) {
    let (answer, memo) = observed(&world.home, || pin.produce::<ClashCount>(all(), count));
    (answer.unwrap(), memo)
}

#[test]
fn a_pinned_answer_follows_its_witness_to_where_the_head_has_it() {
    for (at, home) in OWNERS.into_iter().enumerate() {
        let world = world(false, &EVERYWHERE);
        let pin = world.pin();
        assert_eq!(counted(&world, &pin), (1, Memo::Produced));
        assert_eq!(counted(&world, &pin), (1, Memo::Reused));
        world.place(at, APART);
        assert_eq!(clashes(&pin).len(), 1);
        assert_eq!(counted(&world, &pin), (1, Memo::Reused));
        world.place(at, DENIED);
        assert_eq!(clashes(&pin), []);
        assert_eq!(counted(&world, &pin), (0, Memo::Produced));
        world.place(at, home);
        assert_eq!(clashes(&pin).len(), 1);
        assert_eq!(counted(&world, &pin), (1, Memo::Reused), "witness {at}");
    }
}

#[test]
fn an_answer_computed_while_a_witness_was_away_is_nobody_elses() {
    let world = world(false, &EVERYWHERE);
    let pin = world.pin();
    world.place(1, DENIED);
    assert_eq!(counted(&world, &pin), (0, Memo::Produced));
    world.place(1, OWNERS[1]);
    assert_eq!(counted(&world, &pin), (1, Memo::Produced));
    assert_eq!(counted(&world, &world.pin()).0, 1);
}

/// An answer in hand, computed here or reused, when its witness moves.
fn held_while_moving(reuse: bool, to: ScopeKey) -> Result<u64, Error> {
    let world = world(false, &EVERYWHERE);
    let (pin, posture) = (world.pin(), world.posture());
    if reuse {
        assert_eq!(counted(&world, &pin), (1, Memo::Produced));
    }
    let (answer, memo) = observed(&world.home, || {
        pin.produce::<Report>(all(), |reads| {
            let seen = match reuse {
                true => reads.produce::<ClashCount, _, _>(all(), count)?,
                false => count(reads)?,
            };
            edit(&world.author, |d| d.move_scope(world.parts[1], to));
            Ok(seen)
        })
    });
    assert_eq!(world.posture(), posture);
    assert_eq!(memo == Memo::Reused, reuse);
    answer
}

#[test]
fn a_held_answer_is_refused_once_its_witness_is_out_of_reach() {
    for reuse in [false, true] {
        let refused = held_while_moving(reuse, DENIED);
        assert!(
            matches!(refused, Err(Error::ReleaseUnavailable)),
            "reused: {reuse}, {refused:?}"
        );
        assert_eq!(held_while_moving(reuse, APART).unwrap(), 1);
    }
}

#[test]
fn a_stored_answer_keeps_its_witnesses_across_a_reopen() {
    let disk = RamDisk::new();
    let world = on(&disk, false, &EVERYWHERE);
    edit(&world.author, |d| meet(d, world.parts));
    let pin = world.pin();
    let commit = pin.commit();
    let stored = world
        .home
        .produce_persisted::<ClashCount>(&pin, all(), count);
    assert_eq!(stored.unwrap(), 1);
    let (reader, author) = (world.reader.principal(), world.author.principal());
    let parts = world.parts;
    drop(pin);
    drop(world);
    let home = open(&disk, false);
    let (author, reader) = (home.session(author).unwrap(), home.session(reader).unwrap());
    let world = World {
        home,
        author,
        reader,
        parts,
    };
    let pin = world.reader.pin_at(commit).unwrap();
    world.place(1, DENIED);
    assert_eq!(counted(&world, &pin).0, 0);
    world.place(1, APART);
    assert_eq!(counted(&world, &pin), (1, Memo::Reused));
}

#[test]
fn memos_stay_while_rows_the_reader_never_sees_come_and_go() {
    let world = world(false, &EVERYWHERE);
    assert_eq!(counted(&world, &world.pin()), (1, Memo::Produced));
    let posture = world.posture();
    let mut hidden: Vec<Parts> = Vec::new();
    for _ in 0..4 {
        hidden.extend(edit(&world.author, |d| {
            (0..250)
                .map(|gap| {
                    let mut insert = || {
                        d.in_scope(DENIED).insert(Part {
                            gap,
                            second: None,
                            third: None,
                        })
                    };
                    let parts = [insert()?, insert()?, insert()?];
                    meet(d, parts).map(|()| parts)
                })
                .collect::<Result<Vec<_>, Error>>()
        }));
        assert_eq!(counted(&world, &world.pin()), (1, Memo::Reused));
    }
    for parts in hidden.chunks(250) {
        edit(&world.author, |d| {
            parts.iter().try_for_each(|parts| part_from(d, parts[0]))
        });
        assert_eq!(counted(&world, &world.pin()), (1, Memo::Reused));
    }
    assert_eq!(world.posture(), posture);
}
