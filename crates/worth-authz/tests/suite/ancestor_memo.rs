//! One access remembers each entity's inherited grants: rows under a shared
//! folder chain expand it once, answers match a fresh access per row, and a
//! traversal over budget fails however many decisions came first.

use worth_authz::{
    Ability, Audience, Authorizer, Decision, DenialReason, Error, GrantTarget, RebacPolicy, Rights,
};
use worth_id::EntityId;

use super::counting_facts::{CountingFacts, Voucher};
use super::world::{at, principal, row, FactWorld, Seed, MAIN, PARENT};

const DEPTH: u64 = 64;
const FILES: u64 = 1_000;

fn folder(level: u64) -> EntityId {
    row(1, level).entity()
}

/// Folders `0 <- 1 <- ... <- DEPTH-1` (each inherits from the one above),
/// `FILES` files in the deepest folder, and a team granted read at the top,
/// write at level 5 and denied write at level 10, so a deny can reach.
fn folder_chain() -> FactWorld {
    let mut world = FactWorld::new();
    let (alice, team) = (principal(1), principal(10));
    world.join(alice, team);
    for level in 1..DEPTH {
        world.relate(folder(level), folder(level - 1));
    }
    for file in 0..FILES {
        world.relate(row(1, 1_000 + file).entity(), folder(DEPTH - 1));
    }
    world.allow(team, &[Ability::Read], GrantTarget::Entity(folder(0)));
    world.allow(team, &[Ability::Write], GrantTarget::Entity(folder(5)));
    world.deny(team, &[Ability::Write], GrantTarget::Entity(folder(10)));
    world
}

#[test]
fn sibling_rows_expand_their_shared_folder_chain_once() {
    let world = folder_chain();
    let facts = CountingFacts::new(&world, Voucher::Unknown);
    let policy = RebacPolicy::new().inherit_through(PARENT);
    let access = Authorizer::new(&facts, &policy)
        .access(Audience::new(principal(1), MAIN, at(0)))
        .expect("access");
    for file in 0..FILES {
        let file = row(1, 1_000 + file);
        assert_eq!(
            access.rights_on_row(file).expect("rights"),
            Rights::of(&[Ability::Read]),
            "read from the top folder; write allowed at 5 but denied at 10"
        );
        assert_eq!(
            access.check(Ability::Write, file).expect("decision"),
            Decision::Denied(DenialReason::ExplicitDeny)
        );
    }
    for level in 0..DEPTH {
        assert_eq!(facts.expansions_of(folder(level)), 1, "folder {level}");
        assert_eq!(
            facts.grant_reads_of(GrantTarget::Entity(folder(level))),
            1,
            "grants of folder {level}"
        );
    }
    assert_eq!(
        facts.expansions(),
        ((DEPTH + FILES) as usize, (DEPTH + FILES) as usize)
    );
}

/// A random hierarchy with cycles and diamonds, grants and denies to several
/// groups, and principals spread over them.
fn tangled_world(seed: u64) -> FactWorld {
    let mut world = FactWorld::new();
    let mut seed = Seed(seed);
    for member in 1..12 {
        world.join(principal(member), principal(20 + seed.below(6)));
    }
    for slot in 0..80 {
        for _ in 0..1 + seed.below(2) {
            world.relate(row(1, slot).entity(), row(1, seed.below(80)).entity());
        }
    }
    for _ in 0..40 {
        let subject = principal(20 + seed.below(6));
        let target = GrantTarget::Entity(row(1, seed.below(80)).entity());
        let ability = Ability::ALL[seed.below(6) as usize];
        if seed.below(5) == 0 {
            world.deny(subject, &[ability], target);
        } else {
            world.allow(subject, &[ability, Ability::Read], target);
        }
    }
    world
}

#[test]
fn a_shared_access_decides_every_row_as_a_fresh_access_does() {
    let policy = RebacPolicy::new().inherit_through(PARENT);
    for seed in [0x51b1, 0x7e57, 0xd1ce] {
        let world = tangled_world(seed);
        let authorizer = Authorizer::new(&world, &policy);
        let mut order = Seed(seed ^ 0xff);
        for who in 1..12 {
            let audience = Audience::new(principal(who), MAIN, at(0));
            let shared = authorizer.access(audience).expect("access");
            for _ in 0..120 {
                let target = row(1, order.below(80));
                let fresh = authorizer.access(audience).expect("access");
                assert_eq!(
                    shared.rights_on_row(target).expect("shared rights"),
                    fresh.rights_on_row(target).expect("fresh rights"),
                    "principal {who}, {target:?}"
                );
                let ability = Ability::ALL[order.below(6) as usize];
                assert_eq!(
                    shared.check(ability, target).expect("shared decision"),
                    authorizer
                        .access(audience)
                        .expect("access")
                        .check(ability, target)
                        .expect("fresh"),
                );
            }
        }
    }
}

#[test]
fn a_row_over_budget_fails_closed_whatever_was_decided_before() {
    let mut world = FactWorld::new();
    for level in 1..30 {
        world.relate(folder(level), folder(level - 1));
    }
    let (shallow, deep) = (row(1, 100), row(1, 101));
    world
        .relate(shallow.entity(), folder(3))
        .relate(deep.entity(), folder(29));
    world.allow(
        principal(1),
        &[Ability::Read],
        GrantTarget::Entity(folder(0)),
    );
    let policy = RebacPolicy::new()
        .inherit_through(PARENT)
        .with_traversal_budget(10);
    let authorizer = Authorizer::new(&world, &policy);
    let audience = Audience::new(principal(1), MAIN, at(0));
    let over = Err(Error::TraversalBudgetExceeded { budget: 10 });

    let warmed = authorizer.access(audience).expect("access");
    assert_eq!(
        warmed.rights_on_row(shallow),
        Ok(Rights::of(&[Ability::Read]))
    );
    assert_eq!(warmed.rights_on_row(deep), over);
    assert_eq!(
        warmed.rights_on_row(deep),
        over,
        "a refusal is not memoized"
    );

    let cold = authorizer.access(audience).expect("access");
    assert_eq!(cold.rights_on_row(deep), over);
    assert_eq!(
        cold.rights_on_row(shallow),
        Ok(Rights::of(&[Ability::Read]))
    );
}
