//! Identity and conflicts across independent executions of the same split.

use worth_id::{Derivation, Domain};
use worth_query_host::{Error, NameSelection, RamDisk, Resolutions, ResolvedName, MAIN};

use super::{edit, open, ordinal, setup, split, Names, Parcel, Role, HIGH};

#[test]
fn full_column_and_parent_match_the_lean_child_preimage() {
    let lean = include_str!("../../../../../proofs/lean/relational/TypedSplit.lean");
    let (_, vector) = lean.split_once("def splitVector : Bytes := [").unwrap();
    let bytes: Vec<u8> = vector
        .split_once(']')
        .unwrap()
        .0
        .split(',')
        .map(|n| n.trim().parse().unwrap())
        .collect();
    let expected = Derivation::new(Domain::PersistentName)
        .fixed(&bytes)
        .finish();
    let home = open(&RamDisk::new());
    let (s, parent, [_, a, b]) = setup(&home);
    let children = split(&s, parent, a, b, false);
    assert_eq!(children[1].id().to_bytes(), expected);
    let pin = s.pin().unwrap();
    assert_eq!(
        pin.resolve_side::<Names, _>(children[1], Role::Side, &ordinal(1))
            .unwrap(),
        ResolvedName::Ambiguous {
            candidates: vec![b.id()]
        }
    );
    // The holder's allocation and the ordering of its siblings are absent
    // from the vector. A fresh home allocates different holders.
    let other = open(&RamDisk::new());
    let (s, parent, [_, _, _]) = setup(&other);
    let other_children = edit(&s, |w| {
        let c = w.insert(Parcel { area: 11 })?;
        let d = w.insert(Parcel { area: 9 })?;
        w.split_entity::<Names, _>(parent, Role::Side, &[(ordinal(HIGH), c), (ordinal(1), d)])
    })
    .unwrap();
    assert_eq!(other_children, [children[1], children[0]]);
}

#[test]
fn a_different_split_is_a_conflict_and_cannot_publish_mixed_children() {
    let home = open(&RamDisk::new());
    let (s, parent, [_, a, b]) = setup(&home);
    let fork = s.branches().create("other").unwrap();
    s.branches().switch(fork).unwrap();
    let other = edit(&s, |w| {
        let c = w.insert(Parcel { area: 10 })?;
        let d = w.insert(Parcel { area: 10 })?;
        w.split_entity::<Names, _>(parent, Role::End, &[(ordinal(1), c), (ordinal(HIGH), d)])
    })
    .unwrap();
    s.branches().switch(MAIN).unwrap();
    let accepted = split(&s, parent, a, b, false);
    assert_ne!(accepted[0], other[0]);
    let head = s.pin().unwrap().commit();
    let refused = s
        .branches()
        .merge_branch(fork, &Resolutions::new(), None, None);
    assert!(
        matches!(refused, Err(Error::Relational(inner)) if matches!(*inner,
        worth_relational::Error::MergeConflicts { conflicts: 1 }))
    );
    let pin = s.pin().unwrap();
    assert_eq!(pin.commit(), head);
    assert_eq!(pin.name_of(a.id()).unwrap(), Some(accepted[0]));
    assert!(pin.verify_name(other[0].id().to_bytes()).is_err());
}

#[test]
fn one_sided_split_arrives_on_a_diverged_target() {
    let home = open(&RamDisk::new());
    let (s, parent, [root, a, b]) = setup(&home);
    let fork = s.branches().create("split").unwrap();
    s.branches().switch(fork).unwrap();
    let children = split(&s, parent, a, b, false);
    s.branches().switch(MAIN).unwrap();
    edit(&s, |w| w.set(root, Parcel::AREA, 21)).unwrap();
    s.branches()
        .merge_branch(fork, &Resolutions::new(), None, None)
        .unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.row(root).unwrap().area, 21);
    assert_eq!(pin.name_of(b.id()).unwrap(), Some(children[1]));
    assert_eq!(
        pin.resolve_name(children[0], NameSelection::Exact).unwrap(),
        ResolvedName::Exact(a.id())
    );
    assert_eq!(
        pin.resolve_side::<Names, _>(parent, Role::Side, &ordinal(HIGH))
            .unwrap(),
        ResolvedName::Exact(b.id())
    );
}
