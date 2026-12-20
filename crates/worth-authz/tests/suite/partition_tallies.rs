//! A reader with an absence voucher against one taking the complete walk.
use worth_authz::{
    Ability, Audience, Authorizer, GrantTarget, Hop, PathRule, RebacPolicy, RelationKind,
};
use worth_id::ScopeKey;

use super::counting_facts::{CountingFacts, Voucher};
use super::world::{at, principal, rights, row, FactWorld, Seed, MAIN, PARENT};

#[test]
fn alternating_partitions_read_each_scope_once_and_skip_entity_probes() {
    let mut world = FactWorld::new();
    let who = principal(1);
    world.allow_scopes(who, &[Ability::Read, Ability::Write], &[1, 2, 3, 4]);
    world.deny(who, &[Ability::Write], GrantTarget::Branch(MAIN));
    let facts = CountingFacts::new(&world, Voucher::Honest);
    let policy = RebacPolicy::new().inherit_through(PARENT);
    let access = Authorizer::new(&facts, &policy)
        .access(Audience::new(who, MAIN, at(0)))
        .expect("access");
    for slot in 0..100 {
        for scope in 1..=5 {
            let item = row(scope, slot);
            let expected = if scope == 5 {
                rights(&[])
            } else {
                rights(&[Ability::Read])
            };
            assert_eq!(access.rights_on_row(item).expect("rights"), expected);
            assert_eq!(facts.grant_reads_of(GrantTarget::Entity(item.entity())), 0);
        }
    }
    assert_eq!(facts.expansions(), (0, 0));
    for scope in 1..=5 {
        assert_eq!(
            facts.grant_reads_of(GrantTarget::Scope(ScopeKey::__from_raw_storage(scope))),
            1
        );
    }
}

#[test]
fn randomized_partition_decisions_match_the_full_walk_including_overrides() {
    let (who, group) = (principal(1), principal(2));
    let audience = Audience::new(who, MAIN, at(0));
    let link = RelationKind::new(9);
    let mut rng = Seed(91274);
    for trial in 0..256 {
        let mut world = FactWorld::new();
        world.join(who, group);
        let mut policy = RebacPolicy::new().inherit_through(PARENT);
        for scope in 1..=4 {
            let target = GrantTarget::Scope(ScopeKey::__from_raw_storage(scope));
            world.allow(group, &[Ability::Read, Ability::Write], target);
            if rng.below(2) == 0 {
                world.deny(who, &[Ability::Write], target);
            }
        }
        if rng.below(2) == 0 {
            world.deny(group, &[Ability::Write], GrantTarget::Branch(MAIN));
        }
        let sample = row(1 + rng.below(4), rng.below(5));
        let entity = sample.entity();
        let read = rights(&[Ability::Read]);
        match trial % 8 {
            0 => {}
            1 => {
                world.allow(who, &[Ability::Reveal], GrantTarget::Entity(entity));
            }
            2 => {
                world.deny(group, &[Ability::Read], GrantTarget::Entity(entity));
            }
            3 => {
                let (mid, top) = (row(7, 1).entity(), row(7, 2).entity());
                world.relate(entity, mid).relate(mid, top);
                world.deny(group, &[Ability::Read], GrantTarget::Entity(top));
                world.allow(who, &[Ability::Reveal], GrantTarget::Entity(mid));
            }
            4 => {
                world.relate_through(entity, link, who);
                policy = policy.path(PathRule::deny(read).hop(Hop::out(link)));
            }
            5 => {
                world.relate_through(entity, link, group);
                policy = policy.deny_on_relation(link, read);
            }
            6 => {
                world.relate_through(entity, link, group);
                policy =
                    policy.path(PathRule::allow(rights(&[Ability::Reveal])).hop(Hop::out(link)));
            }
            _ => {
                policy = policy.with_traversal_budget(2);
                let mid = row(7, 1).entity();
                world.relate(entity, mid).relate(mid, row(7, 2).entity());
            }
        }
        let facts = CountingFacts::new(&world, Voucher::Honest);
        let fast = Authorizer::new(&facts, &policy)
            .access(audience)
            .expect("access");
        let full = Authorizer::new(&world, &policy)
            .access(audience)
            .expect("access");
        for item in [row(2, 6), sample, row(1, 8), sample] {
            assert_eq!(
                fast.rights_on_row(item),
                full.rights_on_row(item),
                "trial {trial}"
            );
        }
    }
}
