//! A capability field is disclosed only with read and its own named domain
//! ability: never with read-sensitive alone, never with another capability,
//! and its presence is withheld exactly like its value.

use worth_authz::{
    Ability, AbilityId, Audience, Authorizer, DisclosedField, DisclosedOptional, Disclosure,
    FieldPolicy, GrantTarget, RebacPolicy, Rights, RowShape,
};
use worth_id::ScopeKey;
use worth_value::Value;

use super::world::{at, principal, row, FactWorld, MAIN};

const SALARY: AbilityId = AbilityId::named("acme.hr", "salary");
const MEDICAL: AbilityId = AbilityId::named("acme.hr", "medical");

/// The policy declares both capabilities; an undeclared one is never held.
fn policy() -> RebacPolicy {
    RebacPolicy::new().with_abilities(
        Rights::NONE
            .with(Ability::Custom(SALARY))
            .with(Ability::Custom(MEDICAL)),
    )
}

fn shape() -> RowShape {
    RowShape::new([
        FieldPolicy::Open,
        FieldPolicy::Sensitive,
        FieldPolicy::Capability(SALARY),
    ])
}

fn seen(granted: &[Ability]) -> Option<Vec<DisclosedField>> {
    let mut world = FactWorld::new();
    world.allow(
        principal(1),
        granted,
        GrantTarget::Scope(ScopeKey::__from_raw_storage(1)),
    );
    let policy = policy();
    let access = Authorizer::new(&world, &policy)
        .access(Audience::new(principal(1), MAIN, at(0)))
        .expect("access");
    let values = [Value::Int(1), Value::Int(2), Value::Int(3)];
    Disclosure::at_head(access)
        .project(row(1, 1), &shape(), &values)
        .expect("projects")
        .map(|row| row.fields().to_vec())
}

#[test]
fn only_its_own_capability_discloses_a_capability_field() {
    let (open, sensitive, salary) = (
        DisclosedField::Value(Value::Int(1)),
        DisclosedField::Value(Value::Int(2)),
        DisclosedField::Value(Value::Int(3)),
    );
    let withheld = DisclosedField::Withheld;
    let cases: [(&[Ability], Option<Vec<DisclosedField>>); 5] = [
        (
            &[Ability::Read],
            Some(vec![open.clone(), withheld.clone(), withheld.clone()]),
        ),
        (
            &[Ability::Read, Ability::ReadSensitive, Ability::Reveal],
            Some(vec![open.clone(), sensitive.clone(), withheld.clone()]),
        ),
        (
            &[Ability::Read, Ability::Custom(MEDICAL)],
            Some(vec![open.clone(), withheld.clone(), withheld.clone()]),
        ),
        (
            &[Ability::Read, Ability::Custom(SALARY)],
            Some(vec![open, withheld, salary]),
        ),
        (&[Ability::Custom(SALARY), Ability::ReadSensitive], None),
    ];
    for (granted, expected) in cases {
        assert_eq!(seen(granted), expected, "{granted:?}");
    }
}

#[test]
fn a_withheld_capability_field_hides_whether_it_is_set() {
    let mut world = FactWorld::new();
    let sensitive = [Ability::Read, Ability::ReadSensitive];
    world.allow(
        principal(1),
        &sensitive,
        GrantTarget::Scope(ScopeKey::__from_raw_storage(1)),
    );
    let policy = policy();
    let access = Authorizer::new(&world, &policy)
        .access(Audience::new(principal(1), MAIN, at(0)))
        .expect("access");
    let disclosure = Disclosure::at_head(access)
        .row(row(1, 1), &shape())
        .expect("row");
    assert_eq!(
        disclosure.optional(2, || Some(5)),
        DisclosedOptional::<i32>::Withheld
    );
    assert_eq!(
        disclosure.optional(2, || None),
        DisclosedOptional::<i32>::Withheld
    );
    assert_eq!(
        disclosure.optional(1, || Some(5)),
        DisclosedOptional::Present(5)
    );
}
