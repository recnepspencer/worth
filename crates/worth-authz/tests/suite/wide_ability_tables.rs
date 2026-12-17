//! A policy declaring far more than 64 domain abilities, across several
//! namespaces, decides each one by its own dense slot: grants, denies,
//! capability fields and revocations reach exactly the ability they name,
//! in every lane of the mask.

use worth_authz::{
    Ability, AbilityId, Audience, Authorizer, Decision, DenialReason, DisclosedField, Disclosure,
    FieldPolicy, GrantTarget, RebacPolicy, Rights, RowShape,
};
use worth_value::Value;

use super::world::{at, principal, row, FactWorld, MAIN};

/// `count` abilities of `namespace`.
fn abilities(namespace: &str, count: usize) -> Vec<Ability> {
    (0..count)
        .map(|n| Ability::Custom(AbilityId::named(namespace, &format!("ability_{n}"))))
        .collect()
}

#[test]
fn every_ability_of_a_wide_table_is_granted_and_denied_on_its_own() {
    let declared = [
        abilities("acme.billing", 120),
        abilities("acme.review", 120),
    ]
    .concat();
    let policy = RebacPolicy::new().with_abilities(Rights::of(&declared));
    assert_eq!(policy.abilities().domain().len(), 240);
    let mut world = FactWorld::new();
    let alice = principal(1);
    let item = row(1, 1);
    let scope = GrantTarget::Scope(item.scope());
    let granted: Vec<Ability> = declared.iter().copied().step_by(2).collect();
    for chunk in granted.chunks(40) {
        world.allow(alice, &[chunk, &[Ability::Read]].concat(), scope);
    }
    let denied: Vec<Ability> = granted.iter().copied().step_by(7).collect();
    world.deny(alice, &denied, GrantTarget::Entity(item.entity()));
    let access = Authorizer::new(&world, &policy)
        .access(Audience::new(alice, MAIN, at(0)))
        .expect("access");
    for (n, &ability) in declared.iter().enumerate() {
        let expected = if denied.contains(&ability) {
            Decision::Denied(DenialReason::ExplicitDeny)
        } else if n % 2 == 0 {
            Decision::Allowed
        } else {
            Decision::Denied(DenialReason::NotGranted)
        };
        assert_eq!(access.check(ability, item), Ok(expected), "{n}");
    }
    let held = Rights::of(&granted)
        .without(Rights::of(&denied))
        .with(Ability::Read);
    assert_eq!(access.rights_on_row(item), Ok(held));
    assert!(held.domain().len() > 64);
    let all_held: Vec<Ability> = held.iter().collect();
    assert_eq!(
        access.decide(item, Rights::of(&all_held)),
        Ok(Decision::Allowed),
        "one request needing every held ability at once"
    );
}

#[test]
fn a_capability_field_in_any_lane_needs_exactly_its_own_ability() {
    let declared = abilities("acme.hr", 250);
    let policy = RebacPolicy::new().with_abilities(Rights::of(&declared));
    let alice = principal(1);
    let item = row(1, 1);
    let ids: Vec<AbilityId> = policy.abilities().domain().to_vec();
    for probe in [0, 63, 64, 127, 128, 191, 192, 249] {
        let gate = ids[probe];
        let shape = RowShape::new([FieldPolicy::Open, FieldPolicy::Capability(gate)]);
        let values = [Value::Int(1), Value::Int(2)];
        let mut world = FactWorld::new();
        let neighbour = ids[if probe == 0 { 1 } else { probe - 1 }];
        let scope = GrantTarget::Scope(item.scope());
        world.allow(alice, &[Ability::Read, Ability::Custom(neighbour)], scope);
        let seen = |world: &FactWorld| {
            let access = Authorizer::new(world, &policy)
                .access(Audience::new(alice, MAIN, at(0)))
                .expect("access");
            Disclosure::at_head(access)
                .project(item, &shape, &values)
                .expect("projects")
                .map(|row| row.fields().to_vec())
        };
        let withheld = vec![
            DisclosedField::Value(Value::Int(1)),
            DisclosedField::Withheld,
        ];
        assert_eq!(
            seen(&world),
            Some(withheld.clone()),
            "slot {probe}: a neighbour"
        );
        let grant = world.allow(alice, &[Ability::Custom(gate)], scope);
        let observed = vec![
            DisclosedField::Value(Value::Int(1)),
            DisclosedField::Value(Value::Int(2)),
        ];
        assert_eq!(
            seen(&world),
            Some(observed),
            "slot {probe}: its own ability"
        );
        world.revoke(grant);
        assert_eq!(seen(&world), Some(withheld), "slot {probe}: revoked");
    }
}
