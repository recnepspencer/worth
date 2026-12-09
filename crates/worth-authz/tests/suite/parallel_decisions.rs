//! Decisions are pure: threads sharing one fact snapshot and one closure
//! snapshot decide bit-identically to a serial pass, including for a
//! principal already suspended before evaluation starts.

use std::thread;

use worth_authz::{Ability, Audience, Authorizer, ClosureIndex, GrantTarget, RebacPolicy, Rights};

use super::world::{at, principal, row, FactWorld, Seed, MAIN, PARENT};

fn world() -> FactWorld {
    let mut world = FactWorld::new();
    let mut seed = Seed(0x9a7a);
    for member in 1..20 {
        world.join(principal(member), principal(30 + seed.below(10)));
    }
    for slot in 1..40 {
        world.relate(row(1, slot).entity(), row(1, seed.below(40)).entity());
    }
    for _ in 0..30 {
        let target = GrantTarget::Entity(row(1, seed.below(40)).entity());
        world.allow(
            principal(30 + seed.below(10)),
            &[Ability::Read, Ability::Write],
            target,
        );
    }
    world.deny(
        principal(31),
        &[Ability::Write],
        GrantTarget::Scope(row(1, 0).scope()),
    );
    world.suspended.insert(principal(7));
    world
}

fn decide_all(
    world: &FactWorld,
    membership: &ClosureIndex,
    inheritance: &ClosureIndex,
) -> Vec<Rights> {
    let policy = RebacPolicy::new().inherit_through(PARENT);
    let authorizer = Authorizer::new(world, &policy).with_closures(membership, inheritance);
    (1..20)
        .flat_map(|who| {
            let access = authorizer
                .access(Audience::new(principal(who), MAIN, at(0)))
                .expect("access");
            (0..40)
                .map(|slot| access.rights_on_row(row(1, slot)).expect("rights"))
                .collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn eight_threads_decide_exactly_as_one_does() {
    let world = world();
    let membership = ClosureIndex::from_edges(world.memberships.iter().copied());
    let inheritance =
        ClosureIndex::from_edges(world.relations.iter().map(|(from, _, to)| (*from, *to)));
    let serial = decide_all(&world, &membership, &inheritance);
    assert!(
        serial[6 * 40..7 * 40]
            .iter()
            .all(|rights| rights.is_empty()),
        "principal 7 is suspended"
    );
    assert!(serial.iter().any(|rights| rights.contains(Ability::Write)));
    for _ in 0..50 {
        thread::scope(|scope| {
            let workers: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| decide_all(&world, &membership, &inheritance)))
                .collect();
            for worker in workers {
                assert_eq!(worker.join().expect("worker finishes"), serial);
            }
        });
    }
}
