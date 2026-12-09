//! Deny-aware early exit: when the reader vouches that no subject holds a
//! deny, a decision stops at the first ancestors whose allows cover it; when
//! it cannot vouch, the whole hierarchy is visited so a deny still dominates.

use worth_authz::{
    Ability, AbilityId, Audience, Authorizer, ClosureIndex, Decision, DenialReason, Disclosure,
    GrantTarget, RebacPolicy, Rights,
};
use worth_id::EntityId;

use super::counting_facts::{CountingFacts, Voucher};
use super::world::{at, principal, row, FactWorld, Seed, MAIN, PARENT};

const ANCESTORS: u64 = 10_000;

fn ancestor(depth: u64) -> EntityId {
    row(1, depth).entity()
}

/// A row (depth 0) under a chain of `ANCESTORS` ancestors, read granted to
/// alice at depth 1.
fn deep_chain() -> FactWorld {
    chain(ANCESTORS)
}

fn chain(ancestors: u64) -> FactWorld {
    let mut world = FactWorld::new();
    for depth in 1..=ancestors {
        world.relate(ancestor(depth - 1), ancestor(depth));
    }
    world.allow(
        principal(1),
        &[Ability::Read],
        GrantTarget::Entity(ancestor(1)),
    );
    world
}

fn decide(facts: &CountingFacts<'_>, needed: Rights) -> Decision {
    let policy = RebacPolicy::new().inherit_through(PARENT);
    Authorizer::new(facts, &policy)
        .access(Audience::new(principal(1), MAIN, at(0)))
        .expect("access")
        .decide(row(1, 0), needed)
        .expect("decision")
}

#[test]
fn a_grant_beside_the_row_decides_without_walking_ten_thousand_ancestors() {
    let world = deep_chain();
    let facts = CountingFacts::new(&world, Voucher::Honest);
    assert_eq!(
        decide(&facts, Rights::of(&[Ability::Read])),
        Decision::Allowed
    );
    let (entities, reads) = facts.expansions();
    assert!(
        entities <= 2 && reads <= 2,
        "expanded {entities} entities in {reads} reads"
    );
    assert_eq!(facts.grant_reads_of(GrantTarget::Entity(ancestor(2))), 0);

    let unknown = CountingFacts::new(&world, Voucher::Unknown);
    assert_eq!(
        decide(&unknown, Rights::of(&[Ability::Read])),
        Decision::Allowed
    );
    assert_eq!(
        unknown.expansions().0,
        ANCESTORS as usize + 1,
        "without a voucher every ancestor is visited"
    );
}

#[test]
fn a_deep_deny_still_dominates_when_the_reader_reports_denies() {
    let mut world = deep_chain();
    world.deny(
        principal(1),
        &[Ability::Read],
        GrantTarget::Entity(ancestor(5)),
    );
    let facts = CountingFacts::new(&world, Voucher::Honest);
    assert_eq!(
        decide(&facts, Rights::of(&[Ability::Read])),
        Decision::Denied(DenialReason::ExplicitDeny)
    );
    assert_eq!(
        facts.expansions_of(ancestor(ANCESTORS)),
        1,
        "the walk completed"
    );
}

#[test]
fn a_deny_met_despite_the_voucher_hands_the_decision_to_the_full_walk() {
    let mut world = deep_chain();
    world.deny(
        principal(1),
        &[Ability::Read],
        GrantTarget::Entity(ancestor(1)),
    );
    let facts = CountingFacts::new(&world, Voucher::Claim(false));
    assert_eq!(
        decide(&facts, Rights::of(&[Ability::Read])),
        Decision::Denied(DenialReason::ExplicitDeny)
    );
}

#[test]
fn needed_rights_accumulate_across_ancestors_before_the_walk_stops() {
    let mut world = deep_chain();
    let publish = Ability::Custom(AbilityId::new(3).expect("slot"));
    world.allow(principal(1), &[publish], GrantTarget::Entity(ancestor(40)));
    let facts = CountingFacts::new(&world, Voucher::Honest);
    let both = Rights::of(&[Ability::Read, publish]);
    assert_eq!(decide(&facts, both), Decision::Allowed);
    assert!(
        facts.expansions().0 <= 41,
        "stops once depth 40 completes the set"
    );
    let absent = Rights::of(&[Ability::Read, Ability::Write]);
    assert_eq!(
        decide(&CountingFacts::new(&world, Voucher::Honest), absent),
        Decision::Denied(DenialReason::NotGranted)
    );
}

/// A random hierarchy and grants; principals 1-5 hold denies through their
/// group, principals 6-11 never do.
fn mixed_world(seed: u64) -> FactWorld {
    let mut world = FactWorld::new();
    let mut seed = Seed(seed);
    for member in 1..12 {
        let group = if member < 6 { 20 } else { 21 + seed.below(4) };
        world.join(principal(member), principal(group));
    }
    for slot in 0..60 {
        world.relate(row(1, slot).entity(), row(1, seed.below(60)).entity());
    }
    for _ in 0..30 {
        let target = GrantTarget::Entity(row(1, seed.below(60)).entity());
        let granted = [Ability::ALL[seed.below(6) as usize], Ability::Read];
        world.allow(principal(20 + seed.below(5)), &granted, target);
    }
    for _ in 0..6 {
        let target = GrantTarget::Entity(row(1, seed.below(60)).entity());
        world.deny(
            principal(20),
            &[Ability::ALL[seed.below(6) as usize]],
            target,
        );
    }
    world
}

#[test]
fn vouched_decisions_match_the_complete_walk_on_random_worlds() {
    let policy = RebacPolicy::new().inherit_through(PARENT);
    for seed in [0xe41, 0x5afe, 0xb0a7] {
        let world = mixed_world(seed);
        let vouched = CountingFacts::new(&world, Voucher::Honest);
        let mut draw = Seed(seed + 1);
        for who in 1..12 {
            let audience = Audience::new(principal(who), MAIN, at(0));
            let fast = Authorizer::new(&vouched, &policy)
                .access(audience)
                .expect("access");
            let full = Authorizer::new(&world, &policy)
                .access(audience)
                .expect("access");
            for _ in 0..80 {
                let target = row(1, draw.below(60));
                let needed = Rights::of(&[
                    Ability::ALL[draw.below(6) as usize],
                    Ability::ALL[draw.below(6) as usize],
                ]);
                let expected = full.rights_on_row(target).expect("rights").covers(needed);
                assert_eq!(
                    fast.allows(target, needed),
                    Ok(expected),
                    "{who} {target:?}"
                );
                assert_eq!(fast.decide(target, needed), full.decide(target, needed));
            }
        }
    }
}

#[test]
fn early_exit_reads_ancestors_from_a_maintained_inheritance_closure() {
    let world = chain(200);
    let inheritance =
        ClosureIndex::from_edges(world.relations.iter().map(|(from, _, to)| (*from, *to)));
    let facts = CountingFacts::new(&world, Voucher::Honest);
    let policy = RebacPolicy::new().inherit_through(PARENT);
    let access = Authorizer::new(&facts, &policy)
        .with_inheritance_closure(&inheritance)
        .access(Audience::new(principal(1), MAIN, at(0)))
        .expect("access");
    let disclosure = Disclosure::at_head(access);
    assert_eq!(
        disclosure.allows(row(1, 0), Rights::of(&[Ability::Read])),
        Ok(true)
    );
    assert_eq!(
        facts.expansions(),
        (0, 0),
        "the closure answers inheritance"
    );
    assert_eq!(facts.grant_reads_of(GrantTarget::Entity(ancestor(2))), 0);
}
