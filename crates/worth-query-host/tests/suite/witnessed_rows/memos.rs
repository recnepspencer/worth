//! A memoized answer stands only while each witness it was read from may
//! still be read, though neither the pin nor the reader's posture moved.

use crate::suite::one_job::{DemandOnce, PersistOnce};
use worth_query_decl::NoRefusal;
use worth_query_host::{Confined, Demanded, Reading, Work};

use super::*;
use crate::suite::fixture::{observed, Memo};

const EVERYWHERE: [ScopeKey; 4] = [OWNERS[0], OWNERS[1], OWNERS[2], APART];

pub(super) fn all() -> Reading<'static> {
    Reading::whole_tables(b"clashes").with_queries()
}

pub(super) fn count(
    [_, _, part]: Parts,
) -> impl Fn(&Confined<'_, Yard>, &Work) -> Result<u64, Demanded<NoRefusal>> + Copy {
    move |reads, _| {
        let page = reads.pairs_of_right::<Meet>(part)?;
        Ok(page.complete().unwrap().len() as u64)
    }
}

pub(super) fn counted(world: &World, pin: &PinnedSnapshot<Yard>) -> (u64, Memo) {
    let (answer, memo) = observed(&world.home, || {
        pin.ask_once::<ClashCount>(all(), count(world.parts))
    });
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
        assert_eq!(world.clashes(&pin).len(), 1);
        assert_eq!(counted(&world, &pin), (1, Memo::Reused));
        world.place(at, DENIED);
        assert_eq!(world.clashes(&pin), []);
        assert_eq!(counted(&world, &pin), (0, Memo::Produced));
        world.place(at, home);
        assert_eq!(world.clashes(&pin).len(), 1);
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
        pin.ask_once::<Report>(all(), |reads, work| {
            let seen = match reuse {
                true => reads.produce::<ClashCount>(all(), count(world.parts))?,
                false => count(world.parts)(reads, work)?,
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
        .save::<ClashCount>(&pin, all(), count(world.parts));
    assert_eq!(stored.unwrap(), 1);
    drop(pin);
    let world = reopen(world, &disk);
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
                            spot: None,
                            against: None,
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

/// The gap the reader is shown of the clash, 0 while it is shown none.
fn gap(world: &World, pin: &PinnedSnapshot<Yard>) -> u64 {
    let read = |reads: &Confined<'_, Yard>, _: &Work| {
        let page = reads.pairs_of_right::<Meet>(world.parts[2])?;
        Ok(shown(page).first().map_or(0, |row| row.1))
    };
    let (answer, _) = observed(&world.home, || pin.ask_once::<ClashCount>(all(), read));
    answer.unwrap()
}

fn settled(world: &World) -> EntityId {
    world.clashes(&world.pin())[0].0
}

#[test]
fn a_row_read_while_its_witness_is_away_never_passes_for_an_older_value() {
    let world = world(false, &EVERYWHERE);
    let (clash, first) = (settled(&world), world.pin());
    assert_eq!(gap(&world, &first), 7);
    edit(&world.author, |d| d.set(world.parts[0], Part::GAP, 9));
    assert_eq!(settled(&world), clash, "the same row changed");
    let second = world.pin();
    world.place(1, DENIED);
    assert_eq!(gap(&world, &second), 0);
    world.place(1, OWNERS[1]);
    assert_eq!(gap(&world, &second), 9);
    assert_eq!(gap(&world, &first), 7);
}

#[test]
fn an_answer_reused_while_a_row_is_hidden_is_not_stored_without_it() {
    let world = world(false, &EVERYWHERE);
    let asked = Reading::for_rows(b"matches", &[]).with_queries();
    let matches = |pin: &PinnedSnapshot<Yard>| {
        let (answer, memo) = observed(&world.home, || {
            (world.home).save::<ClashCount>(pin, asked, count(world.parts))
        });
        (answer.unwrap(), memo)
    };
    edit(&world.author, |d| part_from(d, world.parts[0]));
    let none = world.pin();
    let produced = none.ask_once::<ClashCount>(asked, count(world.parts));
    assert_eq!(produced.unwrap(), 0);
    edit(&world.author, |d| meet(d, world.parts));
    let met = world.pin();
    world.place(1, DENIED);
    assert_eq!(matches(&met), (0, Memo::Reused));
    world.place(1, OWNERS[1]);
    assert_eq!(matches(&met), (1, Memo::Produced));
}

fn reopen(world: World, disk: &RamDisk) -> World {
    let (reader, author) = (world.reader.principal(), world.author.principal());
    let parts = world.parts;
    drop(world);
    let home = open(disk, false);
    let (author, reader) = (home.session(author).unwrap(), home.session(reader).unwrap());
    World {
        home,
        author,
        reader,
        parts,
    }
}

fn deleted_clash_stays_absent(persist: bool) {
    let disk = RamDisk::new();
    let world = on(&disk, false, &EVERYWHERE);
    let [_, second, third] = world.parts;
    let insert = |d: &mut Draft<'_, Yard, Edit>, spot| {
        d.in_scope(OWNERS[0]).insert_keyed(
            b"first",
            Part {
                gap: 7,
                spot,
                against: None,
            },
        )
    };
    let first = edit(&world.author, |d| {
        d.set(second, Part::SPOT, Some(second))?;
        let first = insert(d, Some(second))?;
        d.set(third, Part::AGAINST, Some(first.min(second)))?;
        Ok(first)
    });
    let asked = Reading::for_rows(b"matches", &[]).with_queries();
    let read = |world: &World| {
        let pin = world.pin();
        let (answer, memo) = observed(&world.home, || {
            if persist {
                world
                    .home
                    .save::<ClashCount>(&pin, asked, count(world.parts))
            } else {
                pin.ask_once::<ClashCount>(asked, count(world.parts))
            }
        });
        (answer.unwrap(), memo)
    };
    assert_eq!(read(&world), (1, Memo::Produced));
    assert_eq!(read(&world), (1, Memo::Reused));

    // Move only on insertion so the relation epoch stays fixed. The witness
    // returns under the same key each time, but the clash never returns.
    edit(&world.author, |d| d.delete(first));
    edit(&world.author, |d| {
        let hidden = insert(d, None)?;
        d.move_scope(hidden, DENIED)
    });
    let world = if persist { reopen(world, &disk) } else { world };
    assert_eq!(read(&world), (0, Memo::Produced));

    edit(&world.author, |d| d.delete(first));
    assert_eq!(edit(&world.author, |d| insert(d, None)), first);
    assert_eq!(world.clashes(&world.pin()), []);
    assert_eq!(read(&world).0, 0);
    if persist {
        assert_eq!(read(&reopen(world, &disk)).0, 0);
    }
}

#[test]
fn hidden_witness_deletion_cannot_confirm_a_resident_count() {
    deleted_clash_stays_absent(false);
}

#[test]
fn hidden_witness_deletion_cannot_promote_a_recalled_count() {
    deleted_clash_stays_absent(true);
}

#[test]
fn causal_unnamed_report_reuses_its_witnessed_child_after_reopen() {
    let disk = RamDisk::new();
    let world = on(&disk, false, &EVERYWHERE);
    edit(&world.author, |d| meet(d, world.parts));
    let who = world.reader.principal();
    let parts = world.parts;
    let executions = std::cell::Cell::new(0);
    let run = |home: &Home<Yard>| {
        let pin = home.session(who).unwrap().pin().unwrap();
        home.save::<Report>(&pin, all(), |r, _| {
            executions.set(executions.get() + 1);
            r.produce::<ClashCount>(all().publishes(parts[0], Part::GAP), count(parts))
        })
        .unwrap()
    };
    assert_eq!(run(&world.home), 1);
    drop(world);
    executions.set(0);
    assert_eq!(run(&open(&disk, false)), 1);
    assert_eq!(executions.get(), 0);
}

#[test]
fn causal_pair_matches_link_the_count_to_the_right_parts_gap() {
    for matched in [true, false] {
        let world = apart(!matched, &EVERYWHERE);
        let inserted = world.author.pin().unwrap().commit();
        edit(&world.author, |d| meet(d, world.parts));
        let parts = world.parts;
        let pin = world.author.pin().unwrap();
        let result =
            world
                .home
                .save::<ClashCount>(&pin, all().publishes(parts[0], Part::GAP), count(parts));
        assert_eq!(result.unwrap(), u64::from(matched));
        let budget = worth_query_host::CausalBudget {
            max_nodes: 64,
            max_depth: 8,
        };
        let impact = pin.impact(parts[2], Part::GAP, budget).unwrap();
        let tree = pin
            .why_derived(parts[0], Part::GAP, budget)
            .unwrap()
            .unwrap();
        let source = (parts[2].id(), Part::GAP.id());
        assert_eq!(
            impact.derived.contains(&tree.root),
            matched,
            "{impact:?} {tree:?}"
        );
        assert_eq!(
            tree.edges.iter().any(|(_, input)| *input == source),
            matched
        );
        assert_eq!(
            tree.commits.contains(&(source, inserted)),
            matched,
            "{tree:?}"
        );
    }
}

#[derive(Clone, worth_query_decl::WorthBinaryValue)]
#[worth(namespace = "yard.count.clashes")]
pub struct Count {
    entity: EntityId,
    parent: bool,
}
impl worth_query_decl::WorthQuestion for Count {}
impl worth_query_decl::WorthRecipe for ClashCount {
    type Question = Count;
    type Rejection = u64;
}

#[test]
fn equal_band_loses_its_witness_during_validation_without_a_posture_change() {
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    };
    use worth_query_decl::Answer::Answered;
    let pause = Arc::new(AtomicBool::default());
    let (read, wait) = mpsc::channel();
    let (resume, released) = mpsc::channel();
    let released = Mutex::new(released);
    let armed = pause.clone();
    let home = builder(&RamDisk::new(), false)
        .recipe::<ClashCount>(
            async move |mut ctx: worth_query_host::RecipeContext<'_, Yard>, q: Count| {
                if q.parent {
                    return ctx.ask::<ClashCount>(Count { parent: false, ..q }).await;
                }
                let page = ctx.pairs_of_right::<Meet>(EntityRef::new(q.entity)?)?;
                let count = page.complete().unwrap().len() as u64;
                if armed.load(Ordering::SeqCst) {
                    read.send(()).unwrap();
                    released
                        .lock()
                        .unwrap()
                        .recv_timeout(std::time::Duration::from_secs(10))
                        .unwrap();
                }
                Ok(Answered(count))
            },
        )
        .open()
        .unwrap()
        .0;
    let world = enroll(home, &EVERYWHERE);
    edit(&world.author, |d| meet(d, world.parts));
    let question = Count {
        entity: world.parts[2].id(),
        parent: true,
    };
    assert_eq!(
        world.pin().ask::<ClashCount>(question.clone()).unwrap(),
        Answered(1)
    );
    edit(&world.author, |d| d.set(world.parts[2], Part::GAP, 99));
    let posture = world.posture();
    let pin = world.pin();
    let before = world.home.memo_stats().unwrap();
    let bytes = world.home.diagnostics().reading_stats().answer_bytes;
    pause.store(true, Ordering::SeqCst);
    std::thread::scope(|scope| {
        let result = scope.spawn(|| pin.ask::<ClashCount>(question));
        wait.recv_timeout(std::time::Duration::from_secs(10))
            .expect("crossed pair reruns before parent release");
        world.place(1, DENIED);
        resume.send(()).unwrap();
        assert!(matches!(
            result.join().unwrap(),
            Err(Error::ReleaseUnavailable)
        ));
    });
    assert_eq!(world.posture(), posture);
    assert_eq!(world.home.memo_stats().unwrap().hits, before.hits);
    assert_eq!(world.home.diagnostics().reading_stats().answer_bytes, bytes);
    assert_eq!(world.home.diagnostics().reading_stats().staged, 0);
}
