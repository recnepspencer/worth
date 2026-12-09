//! An optional field is present, absent or withheld; a withheld one never
//! reveals, nor even reads, whether it is set.

use std::cell::Cell;

use worth_authz::{
    Ability, Audience, Authorizer, DisclosedOptional, Disclosure, FieldPolicy, GrantTarget,
    RebacPolicy, RowDisclosure, RowShape,
};

use super::world::{at, principal, row, FactWorld, MAIN};

/// Field 0 open, field 1 sensitive, as `who` with `abilities` sees them.
fn disclosure(abilities: &[Ability]) -> RowDisclosure {
    let mut world = FactWorld::new();
    if !abilities.is_empty() {
        world.allow(
            principal(1),
            abilities,
            GrantTarget::Scope(row(1, 1).scope()),
        );
    }
    let policy = RebacPolicy::new();
    let access = Authorizer::new(&world, &policy)
        .access(Audience::new(principal(1), MAIN, at(0)))
        .expect("access");
    Disclosure::at_head(access)
        .row(
            row(1, 1),
            &RowShape::new([FieldPolicy::Open, FieldPolicy::Sensitive]),
        )
        .expect("disclosure")
}

#[test]
fn a_withheld_optional_field_looks_the_same_set_or_unset_and_is_never_read() {
    let read_only = disclosure(&[Ability::Read]);
    let reads = Cell::new(0);
    let read = |value: Option<i64>| {
        reads.set(reads.get() + 1);
        value
    };
    let set = read_only.optional(1, || read(Some(7)));
    let unset = read_only.optional(1, || read(None));
    assert_eq!(
        (set, unset),
        (DisclosedOptional::Withheld, DisclosedOptional::Withheld)
    );
    assert_eq!(reads.get(), 0, "a withheld field's presence is never read");
    assert!(!set.influence_bit());
}

#[test]
fn a_disclosed_optional_field_is_present_or_absent() {
    let sensitive = disclosure(&[Ability::Read, Ability::ReadSensitive]);
    assert_eq!(
        sensitive.optional(1, || Some(7)),
        DisclosedOptional::Present(7)
    );
    assert_eq!(
        sensitive.optional(1, || None::<i64>),
        DisclosedOptional::Absent
    );
    assert_eq!(sensitive.optional(0, || Some(3)).present(), Some(3));
    assert!(DisclosedOptional::<i64>::Absent.influence_bit());
}

#[test]
fn a_hidden_row_withholds_every_optional_field() {
    let hidden = disclosure(&[]);
    for field in [0, 1, 9] {
        assert_eq!(
            hidden.optional(field, || Some(1)),
            DisclosedOptional::Withheld
        );
    }
}
