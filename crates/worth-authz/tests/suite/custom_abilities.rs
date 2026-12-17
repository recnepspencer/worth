//! Consumer-defined domain abilities: named by a canonical identity,
//! granted, denied, inherited, fenced by the head and demanded by the merge
//! gate exactly like built-in ones, and held only under a policy that
//! declares them.

use worth_authz::{
    effective_rights, Ability, AbilityId, Audience, Authorizer, BranchAuthorization, Decision,
    DenialReason, Disclosure, Error, GrantTarget, MergeRequest, RebacPolicy, Rights,
};
use worth_id::BranchId;

use super::world::{at, principal, row, FactWorld, MAIN, PARENT};

const PUBLISH: AbilityId = AbilityId::named("acme.abilities", "publish");
const ARCHIVE: AbilityId = AbilityId::named("acme.abilities", "archive");
const DECLARED: Rights = Rights::NONE
    .with(Ability::Custom(PUBLISH))
    .with(Ability::Custom(ARCHIVE));

fn declared() -> RebacPolicy {
    RebacPolicy::new().with_abilities(DECLARED)
}

#[test]
fn an_ability_identity_is_the_digest_of_its_namespace_and_name() {
    assert_eq!(
        PUBLISH.get(),
        0x8ebc_9c97_39d6_dd8f,
        "the persisted digest never moves"
    );
    assert_eq!(AbilityId::named("acme.abilities", "publish"), PUBLISH);
    assert_ne!(AbilityId::named("acme.billing", "publish"), PUBLISH);
    assert_ne!(
        AbilityId::named("acme.ab", "ilities.publish"),
        AbilityId::named("acme.abilities", "publish"),
        "the separator keeps namespace and name apart"
    );
    assert_eq!(AbilityId::from_digest(PUBLISH.get()), PUBLISH);
    assert_eq!(
        Ability::Custom(PUBLISH).to_string(),
        "ability#8ebc9c9739d6dd8f"
    );
}

#[test]
fn rights_sets_mix_built_in_and_domain_abilities() {
    let (publish, archive) = (Ability::Custom(PUBLISH), Ability::Custom(ARCHIVE));
    let mixed = Rights::of(&[publish, Ability::Read, archive]);
    assert!(mixed.contains(publish) && mixed.contains(archive) && mixed.contains(Ability::Read));
    let other = Ability::Custom(AbilityId::named("acme.abilities", "other"));
    assert!(!mixed.contains(other) && !mixed.contains(Ability::Write));
    let (low, high) = if PUBLISH < ARCHIVE {
        (publish, archive)
    } else {
        (archive, publish)
    };
    assert_eq!(
        mixed.iter().collect::<Vec<_>>(),
        [Ability::Read, low, high],
        "built-in abilities first, then domain abilities by ascending identity"
    );
    assert_eq!(
        Rights::of(&[archive, publish]),
        Rights::of(&[publish, archive, publish])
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
    assert_eq!(mixed.domain().len(), 2);
}

#[test]
fn a_set_holds_at_most_one_programs_worth_of_domain_abilities() {
    let full = (0..Rights::DOMAIN_CAPACITY).fold(Rights::NONE, |rights, n| {
        rights.with(Ability::Custom(AbilityId::named(
            "acme.wide",
            &format!("a{n}"),
        )))
    });
    assert_eq!(full.domain().len(), Rights::DOMAIN_CAPACITY);
    assert!(full.domain().windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(
        full.union(full),
        full,
        "a union of held abilities does not grow"
    );
    let past = Ability::Custom(AbilityId::named("acme.wide", "past"));
    let refused = std::panic::catch_unwind(|| full.with(past));
    assert!(refused.is_err(), "a 257th domain ability is refused");
}

#[test]
fn an_undeclared_domain_ability_is_never_held() {
    let mut world = FactWorld::new();
    let alice = principal(1);
    let item = row(1, 2);
    let publish = Ability::Custom(PUBLISH);
    world.allow(
        alice,
        &[Ability::Read, publish],
        GrantTarget::Scope(item.scope()),
    );
    let undeclared = RebacPolicy::new();
    let access = Authorizer::new(&world, &undeclared)
        .access(Audience::new(alice, MAIN, at(0)))
        .expect("access");
    assert_eq!(access.rights_on_row(item), Ok(Rights::of(&[Ability::Read])));
    assert_eq!(
        access.check(publish, item),
        Ok(Decision::Denied(DenialReason::NotGranted))
    );
    let policy = declared();
    let access = Authorizer::new(&world, &policy)
        .access(Audience::new(alice, MAIN, at(0)))
        .expect("access");
    assert_eq!(
        access.rights_on_row(item),
        Ok(Rights::of(&[Ability::Read, publish]))
    );
    assert_eq!(access.check(publish, item), Ok(Decision::Allowed));
    assert_eq!(policy.abilities(), DECLARED);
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
    let policy = declared().inherit_through(PARENT);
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
        access.check(Ability::Custom(ARCHIVE), item),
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
    let policy = declared();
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
    let governance = BranchAuthorization::all_from(declared());
    let missing = Some(Error::MissingRight {
        principal: alice,
        ability: publish,
        target: GrantTarget::Branch(MAIN),
    });
    assert_eq!(
        governance.merge_gate().admit(&world, &request).err(),
        missing
    );
    world.allow(alice, &[publish], GrantTarget::Branch(MAIN));
    assert!(governance.merge_gate().admit(&world, &request).is_ok());
    let undeclared = BranchAuthorization::all_from(RebacPolicy::new());
    assert_eq!(
        undeclared.merge_gate().admit(&world, &request).err(),
        missing,
        "a granted ability the policy does not declare opens nothing"
    );
}
