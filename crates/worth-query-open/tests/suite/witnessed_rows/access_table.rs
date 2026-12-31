//! Every combination of three witnesses, through every door that shows rows.

use worth_query_host::RowChange;
use worth_query_ops::PinnedSnapshotOpsExt;
use worth_query_ops::{OpsConflictReviewExt, OpsReadExt};

use super::*;

/// What the reader is told by the settled page, the pairs of an end, the row's own field, a live
/// page as the row comes and goes, history and a merge review.
#[derive(Debug, PartialEq)]
struct Told {
    page: Vec<(EntityId, u64)>,
    by_end: Vec<(EntityId, u64)>,
    readable: Vec<bool>,
    gap: Vec<String>,
    live: [Seen; 3],
    rows_disclosed: u64,
    history: Vec<(EntityId, u64)>,
    landed: Vec<RowChange>,
    review: String,
}

fn told(twin: bool, bits: usize, known: Option<EntityId>) -> Told {
    let readable: Vec<_> = (OWNERS.iter().enumerate())
        .filter(|(at, _)| bits & (1 << at) != 0)
        .map(|(_, scope)| *scope)
        .collect();
    let world = apart(twin, &readable);
    let source = world.author.branches().create("source").unwrap();
    for who in [&world.author, &world.reader] {
        let rights = &[Ability::Read, Ability::Write];
        let label = format!("{:?} on source", who.principal());
        grant(
            &world.home,
            (&label, who.principal()),
            rights,
            GrantTarget::Branch(source),
        );
    }
    let merges = &[Ability::Merge];
    let reader = ("reader merges", world.reader.principal());
    grant(&world.home, reader, merges, GrantTarget::Branch(MAIN));
    let author = ("author merges", world.author.principal());
    grant(&world.home, author, merges, GrantTarget::Branch(MAIN));
    let review = reviewed(&world, source);
    let mut live = world.page();
    let before = live.poll();
    let target = world.pin();
    world
        .author
        .branches()
        .merge_branch(source, None, None)
        .unwrap();
    let settled = live.poll();
    let pin = world.pin();
    let probe = anywhere(&world);
    let page = || pin.settled::<ClashAreas>(probe).unwrap();
    let gap = page().complete().unwrap().into_iter();
    let gap = gap.map(|row| format!("{:?}", row.1.value(Clash::GAP)));
    let gap = gap.collect();
    let page = shown(page());
    let by_end = world.clashes(&pin);
    let readable = known.map(|id| {
        let row = GrantTarget::Entity(id);
        world.reader.can(Ability::Read, row).unwrap()
    });
    let readable = readable.into_iter().collect();
    let rows_disclosed = pin.rows_projected();
    edit_ops(&world.author, vec![part_from_op(world.parts[0])]);
    assert_eq!(world.clashes(&world.pin()), [], "retracted at the head");
    let past = world
        .reader
        .pin_at(worth_query_host::PinTarget::Commit(pin.commit()))
        .unwrap();
    Told {
        page,
        by_end,
        readable,
        gap,
        live: [before, settled, live.poll()],
        rows_disclosed,
        history: world.clashes(&past),
        landed: pin
            .diff_from(&target)
            .unwrap()
            .into_iter()
            .filter(|row| row.entity.table() == Clash::SETTLED.layout().table())
            .collect(),
        review,
    }
}

/// The merge that would settle the clash, as the reader is shown it.
fn reviewed(world: &World, source: BranchId) -> String {
    world.author.branches().switch(source).unwrap();
    edit_ops(&world.author, vec![meet_op(world.parts)]);
    world.author.branches().switch(MAIN).unwrap();
    let before = world.reader.pin().unwrap();
    let review = world
        .reader
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    // A merge commit previews authored edits. Its settled rows appear in the published diff.
    assert!(!review.fast_forward());
    assert!(review.conflicts().is_empty());
    let diffs = review.with_candidate(|p| p.diff_from(&before)).unwrap();
    format!("{diffs:?}")
}

#[test]
fn only_a_reader_of_every_witness_is_told_of_the_clash() {
    let everyone = told(false, 7, None);
    let [(clash, 7)] = everyone.page[..] else {
        panic!("{everyone:?}")
    };
    assert_eq!(everyone.by_end, everyone.page);
    assert_eq!(everyone.history, everyone.page);
    assert!(everyone.gap[0].contains('7'), "{:?}", everyone.gap);
    assert!(!everyone.landed.is_empty());
    assert_eq!(everyone.live, [Seen::Rows(0), Seen::Rows(1), Seen::Rows(0)]);
    let shown = told(false, 7, Some(clash));
    assert_eq!(shown.readable, [true]);
    for bits in 0..7 {
        let (seen, twin) = (
            told(false, bits, Some(clash)),
            told(true, bits, Some(clash)),
        );
        assert_eq!(seen, twin, "witnesses {bits:03b}");
        assert!(seen.page.is_empty() && seen.landed.is_empty());
        assert_eq!(seen.readable, [false]);
        assert_eq!(seen.live, [Seen::Rows(0), Seen::Quiet, Seen::Quiet]);
    }
}

#[test]
fn a_control_is_offered_for_the_row_exactly_while_it_can_be_read() {
    let all = world(false, &OWNERS);
    let clash = GrantTarget::Entity(all.clashes(&all.pin())[0].0);
    let can = |session: &Session<Yard>, ability| session.can(ability, clash).unwrap();
    assert!(can(&all.reader, Ability::Read) && can(&all.author, Ability::Read));
    for ability in [Ability::Write, Ability::Delete, Ability::ReadSensitive] {
        assert!(!can(&all.reader, ability) && !can(&all.author, ability));
    }
    all.place(2, DENIED);
    assert!(!can(&all.reader, Ability::Read) && can(&all.author, Ability::Read));
    let part = GrantTarget::Entity(all.parts[0].id());
    assert!(all.author.can(Ability::Write, part).unwrap());
}
