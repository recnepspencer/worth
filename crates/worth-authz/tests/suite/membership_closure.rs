//! A maintained membership closure stands in for the membership walk: it
//! answers group membership while inheritance is still walked, decides alike,
//! and refuses under the traversal budget exactly where the walk refuses.

use worth_authz::{
    Ability, Audience, Authorizer, ClosureIndex, Error, GrantTarget, RebacPolicy, Rights,
};
use worth_id::EntityId;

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
fn a_membership_closure_answers_membership_while_inheritance_is_walked() {
    let world = world();
    let membership = ClosureIndex::from_edges(world.memberships.iter().copied());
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
}

/// Principal 1 in a chain of `groups` nested groups, the last one closing a
/// cycle back to principal 1 when `cyclic`.
fn nested(groups: u64, cyclic: bool) -> FactWorld {
    let mut world = FactWorld::new();
    let chain: Vec<EntityId> = (1..=groups + 1).map(principal).collect();
    for pair in chain.windows(2) {
        world.join(pair[0], pair[1]);
    }
    if cyclic {
        world.join(chain[chain.len() - 1], chain[0]);
    }
    world
}

/// The subjects an access resolves, or its refusal.
fn subjects(authorizer: &Authorizer<'_>) -> Result<Vec<EntityId>, Error> {
    authorizer
        .access(Audience::new(principal(1), MAIN, at(0)))
        .map(|access| access.subjects().collect())
}

#[test]
fn a_membership_closure_refuses_exactly_where_the_walk_does() {
    const GROUPS: u64 = 12;
    for cyclic in [false, true] {
        let world = nested(GROUPS, cyclic);
        let membership = ClosureIndex::from_edges(world.memberships.iter().copied());
        let mut refusals = 0;
        for budget in 0..GROUPS as usize + 4 {
            let policy = RebacPolicy::new().with_traversal_budget(budget);
            let walked = subjects(&Authorizer::new(&world, &policy));
            let closed =
                subjects(&Authorizer::new(&world, &policy).with_membership_closure(&membership));
            assert_eq!(closed, walked, "budget {budget}, cyclic {cyclic}");
            if walked == Err(Error::TraversalBudgetExceeded { budget }) {
                refusals += 1;
            }
        }
        // The walk expands principal 1 and every group it reaches once, so
        // only a budget of at least `1 + groups reached` admits it.
        let reached = GROUPS as usize + usize::from(cyclic);
        assert_eq!(refusals, reached + 1, "cyclic {cyclic}");
    }
}
