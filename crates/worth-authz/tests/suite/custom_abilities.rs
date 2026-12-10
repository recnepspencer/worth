//! Consumer-defined domain abilities: granted, denied, inherited, fenced by
//! the head and demanded by the merge gate exactly like built-in ones.

use worth_authz::{
    effective_rights, Ability, AbilityId, Audience, Authorizer, BranchAuthorization, Decision,
    DenialReason, Disclosure, Error, GrantTarget, MergeRequest, RebacPolicy, Rights,
};
use worth_id::BranchId;

use super::world::{at, principal, row, FactWorld, MAIN, PARENT};

const PUBLISH: AbilityId = match AbilityId::new(0) {
    Some(id) => id,
    None => panic!("slot 0 exists"),
};

fn custom(slot: u32) -> Ability {
    Ability::Custom(AbilityId::new(slot).expect("slot below capacity"))
}

#[test]
fn rights_sets_mix_built_in_and_domain_abilities() {
    let (publish, archive) = (Ability::Custom(PUBLISH), custom(63));
    let mixed = Rights::of(&[Ability::Read, publish, archive]);
    assert!(mixed.contains(publish) && mixed.contains(archive) && mixed.contains(Ability::Read));
    assert!(!mixed.contains(custom(1)) && !mixed.contains(Ability::Write));
    assert_eq!(
        mixed.iter().collect::<Vec<_>>(),
        [Ability::Read, publish, archive],
        "built-in abilities first, then domain abilities by slot"
    );
    let publish_only = Rights::NONE.with(publish);
    assert!(mixed.covers(publish_only) && !publish_only.covers(mixed));
    assert_eq!(mixed.intersect(publish_only), publish_only);
    assert_eq!(
        mixed.without(publish_only),
        Rights::of(&[Ability::Read, archive])
    );
    assert_eq!(
        publish_only.union(Rights::of(&[Ability::Read, archive])),
        mixed
    );
    assert!(mixed.without(mixed).is_empty() && !publish_only.is_empty());
    assert_eq!(effective_rights(mixed, publish_only), publish_only);
    assert_eq!(AbilityId::new(AbilityId::CAPACITY), None);
    assert_eq!(publish.to_string(), "custom-0");
    assert_eq!(
        format!("{mixed:?}"),
        "{Read, Custom(AbilityId(0)), Custom(AbilityId(63))}"
    );
}

#[test]
fn a_domain_ability_is_inherited_and_a_domain_deny_dominates() {
    let mut world = FactWorld::new();
    let (alice, team) = (principal(1), principal(10));
    let (folder, item) = (row(1, 1), row(1, 2));
    let publish = Ability::Custom(PUBLISH);
    world
        .join(alice, team)
        .relate(item.entity(), folder.entity());
    world.allow(
        team,
        &[Ability::Read, publish],
        GrantTarget::Entity(folder.entity()),
    );
    let policy = RebacPolicy::new().inherit_through(PARENT);
    let decide = |world: &FactWorld| {
        Authorizer::new(world, &policy)
            .access(Audience::new(alice, MAIN, at(0)))
            .expect("access")
            .decide(item, Rights::of(&[Ability::Read, publish]))
            .expect("decision")
    };
    assert_eq!(decide(&world), Decision::Allowed);
    world.deny(alice, &[publish], GrantTarget::Scope(item.scope()));
    assert_eq!(decide(&world), Decision::Denied(DenialReason::ExplicitDeny));
    let access = Authorizer::new(&world, &policy)
        .access(Audience::new(alice, MAIN, at(0)))
        .expect("access");
    assert_eq!(access.rights_on_row(item), Ok(Rights::of(&[Ability::Read])));
    assert_eq!(
        access.check(custom(5), item),
        Ok(Decision::Denied(DenialReason::NotGranted))
    );
}

#[test]
fn a_domain_ability_revoked_at_the_head_is_fenced_from_older_reads() {
    let mut selected_world = FactWorld::new();
    let alice = principal(1);
    let publish = Ability::Custom(PUBLISH);
    let scope = GrantTarget::Scope(row(1, 0).scope());
    selected_world.allow(alice, &[Ability::Read, publish], scope);
    let mut head_world = selected_world.clone();
    head_world.grants.clear();
    head_world.allow(alice, &[Ability::Read], scope);
    let policy = RebacPolicy::new();
    let audience = Audience::new(alice, MAIN, at(0));
    let selected = Authorizer::new(&selected_world, &policy)
        .access(audience)
        .expect("selected");
    let head = Authorizer::new(&head_world, &policy)
        .access(audience)
        .expect("head");
    let fenced = Disclosure::fenced(selected, head).expect("same principal");
    let needed = Rights::of(&[Ability::Read, publish]);
    assert_eq!(fenced.allows(row(1, 3), needed), Ok(false));
    assert_eq!(fenced.rights(row(1, 3)), Ok(Rights::of(&[Ability::Read])));
    assert_eq!(
        fenced.allows(row(1, 3), Rights::of(&[Ability::Read])),
        Ok(true)
    );
}

#[test]
fn the_merge_gate_demands_a_domain_ability_on_the_target() {
    const FEATURE: BranchId = BranchId::new(1);
    let publish = Ability::Custom(PUBLISH);
    let mut world = FactWorld::new();
    let alice = principal(1);
    world.allow(alice, &[Ability::Enter], GrantTarget::Branch(FEATURE));
    world.allow(alice, &[Ability::Merge], GrantTarget::Branch(MAIN));
    let touched = [];
    let request = MergeRequest::new(Audience::new(alice, MAIN, at(0)), FEATURE, &touched)
        .requiring(Rights::NONE.with(publish));
    let governance = BranchAuthorization::all_from(RebacPolicy::new());
    assert_eq!(
        governance.merge_gate().admit(&world, &request).err(),
        Some(Error::MissingRight {
            principal: alice,
            ability: publish,
            target: GrantTarget::Branch(MAIN),
        })
    );
    world.allow(alice, &[publish], GrantTarget::Branch(MAIN));
    assert!(governance.merge_gate().admit(&world, &request).is_ok());
}
