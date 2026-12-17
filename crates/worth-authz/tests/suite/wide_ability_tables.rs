//! A policy declaring far more than 64 domain abilities, across several
//! namespaces, decides each one by its own dense slot: grants, denies,
//! capability fields and revocations reach exactly the ability they name,
//! in every lane of the mask. Sets wider together than any one set holds
//! are refused, never a panic.

use worth_authz::{
    Ability, AbilityId, Audience, Authorizer, Decision, DenialReason, DisclosedField, Disclosure,
    DisclosureReads, FieldPolicy, Grant, GrantTarget, RebacPolicy, Rights, RowShape,
};
use worth_value::Value;

use super::world::{at, grant_id, principal, row, FactWorld, MAIN};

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

#[test]
fn a_union_wider_than_one_set_is_refused_and_one_that_fits_is_kept() {
    let (left, right) = (abilities("acme.left", 200), abilities("acme.right", 57));
    let wide = Rights::of(&left).try_union(Rights::of(&right));
    assert_eq!(wide, None, "257 distinct domain abilities");
    let fits = Rights::of(&left).try_union(Rights::of(&right[..56]));
    assert_eq!(fits.map(|both| both.domain().len()), Some(256));
    let shared = Rights::of(&left).try_union(Rights::of(&[left.as_slice(), &right[..56]].concat()));
    assert_eq!(shared, fits, "a shared ability counts once");
}

#[test]
fn two_denials_of_one_grant_wider_than_one_row_span_to_none() {
    let item = GrantTarget::Scope(row(1, 1).scope());
    let deny = |namespace: &str, count: usize, from: i64| {
        Grant::deny(
            grant_id(1),
            principal(1),
            Rights::of(&abilities(namespace, count)),
            item,
        )
        .starting_at(at(from))
    };
    let (was, is) = (deny("acme.before", 200, 0), deny("acme.after", 200, 5));
    assert_eq!(was.denied_by_either(&is), None);
    assert_eq!(is.denied_by_either(&was), None);
    let narrow = deny("acme.after", 56, 5);
    let spanning = was.denied_by_either(&narrow).expect("256 fit one row");
    assert_eq!(spanning.rights(), was.rights().union(narrow.rights()));
    assert_eq!(spanning.valid_from(), Some(at(0)));
}

#[test]
fn recording_a_row_gating_more_fields_than_one_set_holds_notes_only_held_ones() {
    let declared = abilities("acme.fields", 256);
    let policy = RebacPolicy::new().with_abilities(Rights::of(&declared));
    let alice = principal(1);
    let item = row(1, 1);
    let mut world = FactWorld::new();
    let held = [Ability::Read, declared[3], declared[200]];
    world.allow(alice, &held, GrantTarget::Scope(item.scope()));
    let gates = [("acme.fields", 256), ("acme.undeclared", 64)]
        .into_iter()
        .flat_map(|(namespace, count)| {
            (0..count).map(move |n| AbilityId::named(namespace, &format!("ability_{n}")))
        });
    let shape = RowShape::new(gates.map(FieldPolicy::Capability));
    assert_eq!(shape.len(), 320);
    let access = Authorizer::new(&world, &policy)
        .access(Audience::new(alice, MAIN, at(0)))
        .expect("access");
    let reads = DisclosureReads::default();
    let disclosure = Disclosure::at_head(access).recording(&reads);
    let shown = disclosure.row(item, &shape).expect("discloses");
    assert!(shown.is_visible());
    assert_eq!(reads.still_allowed(&disclosure), Ok(true));
}
