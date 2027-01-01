//! A memoized answer stands only while each witness it was read from may
//! still be read, though neither the pin nor the reader's posture moved.

use super::reports::{reporting, ClashesOf};
use super::*;
use crate::suite::fixture::{observed, Memo};
use crate::suite::one_job::{AskOnce, SaveOnce};
use worth_query_ops::ReadHeadOpsExt;

const EVERYWHERE: [ScopeKey; 4] = [OWNERS[0], OWNERS[1], OWNERS[2], APART];

/// The clashes of the third part, shown on the first.
pub(super) fn clashes([shown_on, _, part]: Parts) -> ClashesOf {
    ClashesOf { part, shown_on }
}

pub(super) fn counted(world: &World, pin: &ReadHead<Yard>) -> (u64, Memo) {
    let (answer, memo) = observed(&world.home, || pin.once::<ClashCount>(clashes(world.parts)));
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
    let (world, reports) = reporting(&RamDisk::new(), &EVERYWHERE);
    let (pin, posture) = (world.pin(), world.posture());
    if reuse {
        assert_eq!(pin.once::<Report>(world.band(0)).unwrap(), 1);
        assert_eq!(reports.take(), [0]);
    }
    let asked = world.band(u32::from(reuse));
    let answer = (reports.hold).during(|| pin.once::<Report>(asked), || world.place(1, to));
    assert_eq!(world.posture(), posture);
    assert_eq!(reports.take(), [u32::from(reuse)], "its child was reused");
    answer
}

#[test]
fn a_held_answer_is_refused_once_its_witness_is_out_of_reach() {
    for reuse in [false, true] {
        let refused = held_while_moving(reuse, DENIED);
        assert!(
            matches!(refused, Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"),
            "reused: {reuse}, {refused:?}"
        );
        assert_eq!(held_while_moving(reuse, APART).unwrap(), 1);
    }
}

#[test]
fn a_stored_answer_keeps_its_witnesses_across_a_reopen() {
    let disk = RamDisk::new();
    let world = on(&disk, false, &EVERYWHERE);
    edit_ops(&world.author, vec![meet_op(world.parts)]);
    let pin = world.pin();
    let commit = pin.commit();
    let stored = world.home.save::<ClashCount>(&pin, clashes(world.parts));
    assert_eq!(stored.unwrap(), 1);
    drop(pin);
    let world = reopen(world, &disk);
    let pin = world
        .reader
        .pin_at(worth_query_host::PinTarget::Commit(commit))
        .unwrap();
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
        hidden.extend(
            edit_ops(
                &world.author,
                vec![YardOp::InsertHiddenClashes {
                    scope: DENIED.get(),
                    count: 250,
                }],
            )
            .triples,
        );
        assert_eq!(counted(&world, &world.pin()), (1, Memo::Reused));
    }
    for parts in hidden.chunks(250) {
        let ops = parts.iter().map(|p| part_from_op(p[0])).collect();
        edit_ops(&world.author, ops);
        assert_eq!(counted(&world, &world.pin()), (1, Memo::Reused));
    }
    assert_eq!(world.posture(), posture);
}

/// The band the reader is shown of the clash, 0 while it is shown none.
fn band(world: &World, pin: &ReadHead<Yard>) -> u64 {
    pin.once::<Report>(world.band(0)).unwrap()
}

fn settled(world: &World) -> EntityId {
    world.clashes(&world.pin())[0].0
}

#[test]
fn a_row_read_while_its_witness_is_away_never_passes_for_an_older_value() {
    let world = world(false, &EVERYWHERE);
    let (clash, first) = (settled(&world), world.pin());
    assert_eq!(band(&world, &first), 1);
    edit_ops(
        &world.author,
        vec![YardOp::SetGap {
            part: world.parts[0],
            gap: 19,
        }],
    );
    assert_eq!(settled(&world), clash, "the same row changed");
    let second = world.pin();
    world.place(1, DENIED);
    assert_eq!(band(&world, &second), 0);
    world.place(1, OWNERS[1]);
    assert_eq!(band(&world, &second), 2);
    assert_eq!(band(&world, &first), 1);
}

#[test]
fn an_answer_reused_while_a_row_is_hidden_is_not_stored_without_it() {
    let world = world(false, &EVERYWHERE);
    let asked = clashes(world.parts);
    let matches = |pin: &ReadHead<Yard>| {
        let (answer, memo) = observed(&world.home, || world.home.save::<ClashCount>(pin, asked));
        (answer.unwrap(), memo)
    };
    edit_ops(&world.author, vec![part_from_op(world.parts[0])]);
    let none = world.pin();
    let produced = none.once::<ClashCount>(asked);
    assert_eq!(produced.unwrap(), 0);
    edit_ops(&world.author, vec![meet_op(world.parts)]);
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
    let first = edit_ops(
        &world.author,
        vec![YardOp::SeedKeyedClash { second, third }],
    )
    .parts[0];
    let asked = clashes(world.parts);
    let read = |world: &World| {
        let pin = world.pin();
        let (answer, memo) = observed(&world.home, || {
            if persist {
                world.home.save::<ClashCount>(&pin, asked)
            } else {
                pin.once::<ClashCount>(asked)
            }
        });
        (answer.unwrap(), memo)
    };
    assert_eq!(read(&world), (1, Memo::Produced));
    assert_eq!(read(&world), (1, Memo::Reused));

    // Move only on insertion so the relation epoch stays fixed. The witness
    // returns under the same key each time, but the clash never returns.
    edit_ops(&world.author, vec![YardOp::DeletePart { part: first }]);
    edit_ops(
        &world.author,
        vec![YardOp::InsertKeyedAndMove {
            scope: OWNERS[0].get(),
            key: text("first"),
            move_to: DENIED.get(),
        }],
    );
    let world = if persist { reopen(world, &disk) } else { world };
    assert_eq!(read(&world), (0, Memo::Produced));

    edit_ops(&world.author, vec![YardOp::DeletePart { part: first }]);
    assert_eq!(
        edit_ops(
            &world.author,
            vec![YardOp::InsertPartKeyed {
                scope: OWNERS[0].get(),
                key: text("first"),
                gap: 7,
                spot: None,
                against: None,
            }],
        )
        .parts[0],
        first
    );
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
fn a_report_that_publishes_nothing_is_recalled_with_its_witnessed_child_after_reopen() {
    let disk = RamDisk::new();
    let (world, reports) = reporting(&disk, &EVERYWHERE);
    let (who, asked) = (world.reader.principal(), world.band(1));
    let run = |home: &Home<Yard>| {
        let pin = home.session(who).unwrap().pin().unwrap();
        home.save::<Report>(&pin, asked).unwrap()
    };
    assert_eq!(run(&world.home), 1);
    assert_eq!(reports.take(), [1, 0]);
    drop(world);
    let home = reports.install(settling(&disk, false)).open().unwrap().0;
    assert_eq!(run(&home), 1);
    assert!(reports.take().is_empty());
}

#[test]
fn causal_pair_matches_link_the_count_to_the_right_parts_gap() {
    for matched in [true, false] {
        let world = apart(!matched, &EVERYWHERE);
        let inserted = world.author.pin().unwrap().commit();
        edit_ops(&world.author, vec![meet_op(world.parts)]);
        let parts = world.parts;
        let pin = world.author.pin().unwrap();
        let result = world.home.save::<ClashCount>(&pin, clashes(parts));
        assert_eq!(result.unwrap(), u64::from(matched));
        let budget = worth_query_ops::CausalBudget {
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

#[test]
fn hidden_inserts_leave_the_readers_cached_answer_unchanged() {
    let recall = |insert| {
        let world = world(false, &EVERYWHERE);
        assert_eq!(counted(&world, &world.pin()), (1, Memo::Produced));
        if insert {
            let added = edit_ops(
                &world.author,
                vec![YardOp::InsertHiddenClashes {
                    scope: DENIED.get(),
                    count: 2,
                }],
            );
            assert_eq!(added.triples.len(), 2);
        }
        let pin = world.pin();
        crate::suite::one_job::runs::<_, ClashCount, _>(&world.home, &pin, || {
            pin.cached_answer::<ClashCount>(&clashes(world.parts))
                .unwrap()
        })
    };
    let baseline = recall(false);
    assert_eq!(baseline, (Some(worth_query_decl::Reply::Answered(1)), 0));
    assert_eq!(recall(true), baseline);
}
