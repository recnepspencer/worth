//! Every combination of three witnesses, through every door that shows rows.

use worth_query_host::RowChange;

use super::*;

/// What the reader is told by the settled page, a row view, history, a diff
/// and a merge review, as the values and as they print.
#[derive(Debug, PartialEq)]
struct Told {
    page: Vec<(EntityId, u64)>,
    exists: Vec<bool>,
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
    let review = reviewed(&world, source);
    edit(&world.author, |d| meet(d, world.parts));
    let pin = world.pin();
    let page = clashes(&pin);
    let probe = known.map(|id| EntityRef::<Clash>::new(id).unwrap());
    let exists = probe.iter().map(|&row| pin.exists(row).unwrap()).collect();
    let rows_disclosed = pin.rows_projected();
    edit(&world.author, |d| part_from(d, world.parts[0]));
    assert_eq!(clashes(&world.pin()), [], "retracted at the head");
    let past = world.reader.pin_at(pin.commit()).unwrap();
    Told {
        page,
        exists,
        rows_disclosed,
        history: clashes(&past),
        landed: review.0,
        review: review.1,
    }
}

/// The merge that would settle the clash, as the reader is shown it.
fn reviewed(world: &World, source: BranchId) -> (Vec<RowChange>, String) {
    world.author.branches().switch(source).unwrap();
    edit(&world.author, |d| meet(d, world.parts));
    world.author.branches().switch(MAIN).unwrap();
    let review = world.reader.branches().preview_merge(source, None).unwrap();
    let landed = format!("{:?} {:?}", review.landed(), review.landed_values());
    (review.landed_of::<Clash>().unwrap(), landed)
}

#[test]
fn only_a_reader_of_every_witness_is_told_of_the_clash() {
    let everyone = told(false, 7, None);
    let [(clash, 7)] = everyone.page[..] else {
        panic!("{everyone:?}")
    };
    assert_eq!(everyone.history, everyone.page);
    assert!(!everyone.landed.is_empty());
    assert_eq!(told(false, 7, Some(clash)).exists, [true]);
    for bits in 0..7 {
        let (seen, twin) = (
            told(false, bits, Some(clash)),
            told(true, bits, Some(clash)),
        );
        assert_eq!(seen, twin, "witnesses {bits:03b}");
        assert!(seen.page.is_empty() && seen.landed.is_empty());
        assert_eq!(seen.exists, [false]);
    }
}
