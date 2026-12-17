//! A posting schedules each member it names on the root that publishes it.
use std::collections::BTreeSet;
use std::sync::Arc;
use worth_id::{EntityId, TableId};
use worth_value::{
    decode_admitted, encode_column, footprint_edges, DecodeBudget, Error, Footprint,
    RankedFootprint,
};

fn root(n: u64) -> EntityId {
    EntityId::new(TableId::new(1), n, 0)
}

fn member(n: u64) -> EntityId {
    EntityId::new(TableId::new(2), n, 0)
}

fn naming(members: &[u64]) -> RankedFootprint {
    Footprint::Keys(vec![]).referencing(members.iter().map(|&n| member(n)))
}

#[test]
fn a_resolved_posting_round_trips_and_a_misaligned_one_is_refused() {
    let value = naming(&[5, 6]).resolved(vec![Some(root(1)), None]);
    let bytes = encode_column(&value).unwrap();
    let back = decode_admitted::<RankedFootprint>(bytes.as_bytes(), DecodeBudget::STORED);
    assert_eq!(back.unwrap(), value);
    assert_eq!(value.roots().collect::<Vec<_>>(), [root(1)]);
    assert_eq!(value.members().collect::<Vec<_>>(), [member(5), member(6)]);
    assert!(value.unresolved());
    // Before projection a member is its own root.
    let own = naming(&[5]);
    assert_eq!(own.roots().collect::<Vec<_>>(), [member(5)]);
    assert!(own.members().next().is_none() && !own.unresolved());
    let misaligned = naming(&[5, 6]).resolved(vec![Some(root(1))]);
    assert_eq!(misaligned.validate(), Err("footprint resolution length"));
    assert!(matches!(
        encode_column(&misaligned),
        Err(Error::OutOfRange {
            what: "footprint resolution length"
        })
    ));
}

/// The edges into a reader at rank 3 behind the `dirty` roots.
fn edges(dirty: &[u64], reader: RankedFootprint) -> BTreeSet<(u64, u64)> {
    let mut roots: Vec<_> = dirty
        .iter()
        .map(|&n| {
            (
                0,
                (n, root(n)),
                vec![Arc::new(Footprint::Keys(vec![]).into())],
            )
        })
        .collect();
    roots.push((0, (3, root(3)), vec![Arc::new(reader)]));
    for (slot, item) in roots.iter_mut().enumerate() {
        item.0 = slot;
    }
    let mut found = BTreeSet::new();
    footprint_edges(&roots, |a, b| {
        found.insert((roots[a].1 .0, roots[b].1 .0));
        Ok::<_, ()>(())
    })
    .unwrap();
    found
}

#[test]
fn a_reader_waits_for_the_publisher_of_each_member_it_names() {
    let published = || naming(&[7]).resolved(vec![Some(root(1))]);
    // Its publisher may hand the member to any later root before the
    // reader runs, so the reader waits for every root that runs first.
    assert_eq!(edges(&[1, 2], published()), [(1, 3), (2, 3)].into());
    // A publisher that does not run hands nothing over.
    assert_eq!(edges(&[2], published()), [].into());
    // A member no root publishes may come from any of them.
    let orphan = naming(&[7]).resolved(vec![None]);
    assert_eq!(edges(&[1, 2], orphan.clone()), [(1, 3), (2, 3)].into());
    assert!(orphan.covers(root(2), &Footprint::Keys(vec![]).into()));
    // A root named directly is waited for alone.
    let direct = Footprint::Keys(vec![]).referencing([root(1)]);
    assert_eq!(edges(&[1, 2], direct.clone()), [(1, 3)].into());
    let direct = direct.resolved(vec![Some(root(1))]);
    assert_eq!(edges(&[1, 2], direct), [(1, 3)].into());
}
