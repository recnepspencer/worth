//! Row and field disclosure: masks, secret redaction against dual-ability
//! reveal, malformed hidden data, and the head-time revocation fence.

use std::sync::Arc;

use worth_authz::{
    effective_rights, Ability, Audience, Authorizer, DisclosedField, Disclosure, Error,
    FieldPolicy, GrantTarget, RebacPolicy, RowShape,
};
use worth_id::{HomeId, ScopeKey};
use worth_value::{
    seal_secret, KmsScope, LocalKmsProvider, SecretBinding, SecretEnvelope, SecretInput, Value,
};

use super::world::{at, principal, rights, row, FactWorld, MAIN};

fn shape() -> RowShape {
    RowShape::new([
        FieldPolicy::Open,
        FieldPolicy::Sensitive,
        FieldPolicy::Secret,
    ])
}

/// A freshly sealed secret; every seal draws a new salt, so two seals of one
/// plaintext differ.
pub fn sealed(plaintext: i64) -> SecretEnvelope {
    let provider = LocalKmsProvider::from_master_key([9; 32]);
    let scope = KmsScope::new("payroll").expect("scope");
    let binding = SecretBinding {
        home: HomeId::from_bytes([1; 16]),
        entity: row(1, 1).entity(),
        aspect: "pay",
        field: "salary",
        scope: &scope,
    };
    let input = SecretInput::new(&plaintext).expect("encodes");
    seal_secret(&provider, binding, &input).expect("sealed")
}

fn values_with(secret: &SecretEnvelope) -> Vec<Value> {
    vec![
        Value::text("alice"),
        Value::Int(7),
        Value::secret(secret.clone()),
    ]
}

fn values() -> Vec<Value> {
    values_with(&sealed(90_000))
}

fn disclose(
    world: &FactWorld,
    values: &[Value],
) -> Result<Option<worth_authz::DisclosedRow>, Error> {
    let policy = RebacPolicy::new();
    let access =
        Authorizer::new(world, &policy).access(Audience::new(principal(1), MAIN, at(0)))?;
    Disclosure::at_head(access).project(row(1, 1), &shape(), values)
}

#[test]
fn read_alone_discloses_open_fields_and_redacts_secrets() {
    let mut world = FactWorld::new();
    world.allow(
        principal(1),
        &[Ability::Read],
        GrantTarget::Scope(ScopeKey::__from_raw_storage(1)),
    );
    let secret = sealed(90_000);
    let seen = disclose(&world, &values_with(&secret))
        .expect("projects")
        .expect("visible");
    assert_eq!(
        seen.field(0),
        Some(&DisclosedField::Value(Value::text("alice")))
    );
    assert_eq!(seen.field(1), Some(&DisclosedField::Withheld));
    let Some(DisclosedField::Redacted(summary)) = seen.field(2) else {
        panic!(
            "a secret without reveal shows its summary only: {:?}",
            seen.field(2)
        );
    };
    assert_eq!(summary, secret.summary());
    assert!(seen.influence_bit(0) && !seen.influence_bit(1) && seen.influence_bit(2));
}

#[test]
fn revealing_needs_both_read_and_reveal() {
    let mut world = FactWorld::new();
    world.allow(
        principal(1),
        &[Ability::Reveal, Ability::ReadSensitive],
        GrantTarget::Scope(ScopeKey::__from_raw_storage(1)),
    );
    assert_eq!(
        disclose(&world, &values()),
        Ok(None),
        "reveal without read discloses nothing"
    );
    world.allow(
        principal(1),
        &[Ability::Read],
        GrantTarget::Entity(row(1, 1).entity()),
    );
    let secret = sealed(5);
    let seen = disclose(&world, &values_with(&secret))
        .expect("projects")
        .expect("visible");
    assert_eq!(seen.field(1), Some(&DisclosedField::Value(Value::Int(7))));
    assert_eq!(
        seen.field(2),
        Some(&DisclosedField::Revealable(Arc::new(secret)))
    );
}

#[test]
fn hidden_rows_and_withheld_fields_are_never_read() {
    let mut world = FactWorld::new();
    let malformed = [Value::Int(1)];
    assert_eq!(
        disclose(&world, &malformed),
        Ok(None),
        "a hidden malformed row is just hidden"
    );
    world.allow(
        principal(1),
        &[Ability::Read],
        GrantTarget::Scope(ScopeKey::__from_raw_storage(1)),
    );
    let secret_in_sensitive = vec![
        Value::text("a"),
        Value::secret(sealed(1)),
        Value::secret(sealed(2)),
    ];
    assert!(disclose(&world, &secret_in_sensitive)
        .expect("withheld is not read")
        .is_some());
    assert_eq!(
        disclose(&world, &malformed),
        Err(Error::FieldCountMismatch {
            expected: 3,
            found: 1
        })
    );
    let unsealed = vec![Value::text("a"), Value::Int(1), Value::Int(2)];
    assert_eq!(
        disclose(&world, &unsealed),
        Err(Error::UnsealedSecretField { field: 2 })
    );
    let misplaced = vec![
        Value::secret(sealed(1)),
        Value::Int(1),
        Value::secret(sealed(2)),
    ];
    assert_eq!(
        disclose(&world, &misplaced),
        Err(Error::SecretOutsideSecretField { field: 0 })
    );
}

#[test]
fn a_revocation_at_the_head_hides_rows_from_an_older_pinned_read() {
    let mut pinned = FactWorld::new();
    pinned.allow(
        principal(1),
        &[Ability::Read, Ability::ReadSensitive],
        GrantTarget::Scope(ScopeKey::__from_raw_storage(1)),
    );
    let mut head = FactWorld::new();
    head.allow(
        principal(1),
        &[Ability::Read, Ability::Write],
        GrantTarget::Scope(ScopeKey::__from_raw_storage(1)),
    );
    let policy = RebacPolicy::new();
    let audience = Audience::new(principal(1), MAIN, at(0));
    let selected = Authorizer::new(&pinned, &policy)
        .access(audience)
        .expect("access");
    let current = Authorizer::new(&head, &policy)
        .access(audience)
        .expect("access");
    let fenced = Disclosure::fenced(selected.clone(), current).expect("same principal");
    assert_eq!(
        fenced.rights(row(1, 1)).expect("rights"),
        effective_rights(
            rights(&[Ability::Read, Ability::ReadSensitive]),
            rights(&[Ability::Read, Ability::Write])
        )
    );
    let seen = fenced
        .project(row(1, 1), &shape(), &values())
        .expect("projects")
        .expect("visible");
    assert_eq!(
        seen.field(1),
        Some(&DisclosedField::Withheld),
        "sensitive read was revoked at the head"
    );

    let revoked = FactWorld::new();
    let gone = Authorizer::new(&revoked, &policy)
        .access(audience)
        .expect("access");
    let fenced = Disclosure::fenced(selected.clone(), gone).expect("same principal");
    assert_eq!(fenced.project(row(1, 1), &shape(), &values()), Ok(None));

    let other = Authorizer::new(&head, &policy)
        .access(Audience::new(principal(2), MAIN, at(0)))
        .expect("access");
    assert_eq!(
        Disclosure::fenced(selected, other).err(),
        Some(Error::AudienceMismatch {
            selected: principal(1),
            head: principal(2)
        })
    );
}

#[test]
fn row_disclosure_masks_follow_rights_alone() {
    let mut world = FactWorld::new();
    world.allow(
        principal(1),
        &[Ability::Read, Ability::ReadSensitive, Ability::Reveal],
        GrantTarget::Scope(row(1, 1).scope()),
    );
    let policy = RebacPolicy::new();
    let access = Authorizer::new(&world, &policy)
        .access(Audience::new(principal(1), MAIN, at(0)))
        .expect("access");
    let disclosure = Disclosure::at_head(access);
    let visible = disclosure.row(row(1, 1), &shape()).expect("decides");
    assert!(visible.is_visible());
    assert_eq!(visible.field_mask().fields().collect::<Vec<_>>(), [0, 1, 2]);
    assert_eq!(visible.reveal_mask().fields().collect::<Vec<_>>(), [2]);
    let wide = RowShape::new((0..130).map(|index| match index {
        0 | 63 | 64 | 129 => FieldPolicy::Secret,
        _ => FieldPolicy::Open,
    }));
    let mask = disclosure.row(row(1, 1), &wide).expect("wide mask");
    assert_eq!(
        mask.reveal_mask().fields().collect::<Vec<_>>(),
        [0, 63, 64, 129]
    );
    assert_eq!(mask.field_mask().count(), 130);
    let hidden = disclosure.row(row(2, 1), &shape()).expect("decides");
    assert!(!hidden.is_visible());
    assert_eq!(hidden.field_mask().count(), 0);
}
