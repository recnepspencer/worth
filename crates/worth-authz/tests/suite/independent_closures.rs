//! A membership closure and an inheritance closure are independent: either
//! alone answers its relation while the other is traversed, and every
//! combination decides alike.

use worth_authz::{Ability, Audience, Authorizer, ClosureIndex, GrantTarget, RebacPolicy, Rights};

use super::counting_facts::{CountingFacts, Voucher};
use super::world::{at, principal, row, FactWorld, Seed, MAIN, PARENT};

fn world() -> FactWorld {
    let mut world = FactWorld::new();
    let mut seed = Seed(0x1dc);
    for member in 1..15 {
        world.join(principal(member), principal(30 + seed.below(5)));
    }
    for group in 30..35 {
        world.join(principal(group), principal(40 + seed.below(2)));
    }
    for slot in 1..50 {
        world.relate(row(1, slot).entity(), row(1, seed.below(slot)).entity());
    }
    for _ in 0..25 {
        let target = GrantTarget::Entity(row(1, seed.below(50)).entity());
        let ability = Ability::ALL[seed.below(6) as usize];
        if seed.below(4) == 0 {
            world.deny(principal(30 + seed.below(12)), &[ability], target);
        } else {
            world.allow(principal(30 + seed.below(12)), &[ability], target);
        }
    }
    world
}

/// Every principal's rights on every row.
fn decide_all(authorizer: &Authorizer<'_>) -> Vec<Rights> {
    (1..15)
        .flat_map(|who| {
            let access = authorizer
                .access(Audience::new(principal(who), MAIN, at(0)))
                .expect("access");
            (0..50)
                .map(|slot| access.rights_on_row(row(1, slot)).expect("rights"))
                .collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn either_closure_alone_answers_its_relation_and_decides_alike() {
    let world = world();
    let membership = ClosureIndex::from_edges(world.memberships.iter().copied());
    let inheritance =
        ClosureIndex::from_edges(world.relations.iter().map(|(from, _, to)| (*from, *to)));
    let policy = RebacPolicy::new().inherit_through(PARENT);
    let traversed = decide_all(&Authorizer::new(&world, &policy));
    assert!(traversed.iter().any(|rights| !rights.is_empty()));

    let groups_indexed = CountingFacts::new(&world, Voucher::Unknown);
    let authorizer = Authorizer::new(&groups_indexed, &policy).with_membership_closure(&membership);
    assert_eq!(decide_all(&authorizer), traversed);
    assert_eq!(groups_indexed.membership_reads(), 0);
    assert!(
        groups_indexed.expansions().1 > 0,
        "inheritance is still walked"
    );

    let tree_indexed = CountingFacts::new(&world, Voucher::Unknown);
    let authorizer = Authorizer::new(&tree_indexed, &policy).with_inheritance_closure(&inheritance);
    assert_eq!(decide_all(&authorizer), traversed);
    assert_eq!(tree_indexed.expansions(), (0, 0));
    assert!(
        tree_indexed.membership_reads() > 0,
        "membership is still walked"
    );

    let both = Authorizer::new(&world, &policy).with_closures(&membership, &inheritance);
    assert_eq!(decide_all(&both), traversed);
}
