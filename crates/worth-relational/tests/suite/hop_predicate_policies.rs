//! A path rule's outcome is observable to every reader it decides, so
//! each hop predicate of every path rule compares only a field open to
//! every reader. The schema refuses any other, whatever table the hop
//! reaches: an ordinary row's, or the row a principal is placed as, whose
//! hops lead to the very principals a rule decides for.

use worth_authz::{
    Ability, AbilityId, Comparison, FieldPolicy, FieldRef, Hop, HopPredicate, PathRule,
    RebacPolicy, RelationKind, Rights,
};
use worth_id::{SchemaAspectId, TableId};
use worth_relational::{AspectDecl, Error, RelationDecl, Schema};
use worth_value::Value;

/// Payments, and the staff whose principals are placed as rows.
const PAYMENT: TableId = TableId::new(1);
const STAFF: TableId = TableId::new(2);
/// Payment -> staff: who submitted it.
const SUBMITTED_BY: u32 = 1;
/// Payment -> staff: who approves it.
const APPROVER: u32 = 2;
/// Staff -> staff: who manages whom.
const MANAGES: u32 = 3;
/// `[amount: open, memo: sensitive, risk: capability]` of a payment.
const PAYMENT_FIELDS: SchemaAspectId = SchemaAspectId::new(1);
/// `[grade: open, salary: sensitive, review: capability]` of a staff row.
const STAFF_FIELDS: SchemaAspectId = SchemaAspectId::new(2);

/// A payment's risk and a staff review: what a capability field needs.
const ASSESS: AbilityId = AbilityId::named("acme.payments", "assess");
/// What a manager does to a payment beyond reading it.
const SIGN_OFF: AbilityId = AbilityId::named("acme.payments", "sign_off");

/// The field policies of each aspect, by position.
fn fields() -> [FieldPolicy; 3] {
    [
        FieldPolicy::Open,
        FieldPolicy::Sensitive,
        FieldPolicy::Capability(ASSESS),
    ]
}

/// Keeps the entities whose field `index` of `aspect` is at least one.
fn at_least_one(aspect: SchemaAspectId, index: u32) -> HopPredicate {
    HopPredicate::new(FieldRef::new(aspect, index), Comparison::Ge, Value::Int(1))
}

/// A payment's manager approves it: out to its submitter, a placed
/// principal's row the predicate compares, then back to who manages them.
fn manager_approves(staff_field: u32) -> PathRule {
    let approve = Rights::of(&[Ability::Read, Ability::Custom(SIGN_OFF)]);
    PathRule::allow(approve)
        .hop(
            Hop::out(RelationKind::new(SUBMITTED_BY)).when(at_least_one(STAFF_FIELDS, staff_field)),
        )
        .hop(Hop::back(RelationKind::new(MANAGES)))
}

/// A submitter's row is read by the approvers of what it submitted: back
/// to its payments, ordinary rows the predicate compares, then out to
/// their approvers.
fn approvers_read_submitter(payment_field: u32) -> PathRule {
    PathRule::allow(Rights::of(&[Ability::Read]))
        .hop(
            Hop::back(RelationKind::new(SUBMITTED_BY))
                .when(at_least_one(PAYMENT_FIELDS, payment_field)),
        )
        .hop(Hop::out(RelationKind::new(APPROVER)))
}

fn schema_under(rule: PathRule) -> Result<Schema, Error> {
    Schema::builder()
        .table(PAYMENT)
        .table(STAFF)
        .aspect(AspectDecl::fields(PAYMENT_FIELDS, PAYMENT, &fields()))
        .aspect(AspectDecl::fields(STAFF_FIELDS, STAFF, &fields()))
        .relation(RelationDecl::new(SUBMITTED_BY, PAYMENT, STAFF))
        .relation(RelationDecl::new(APPROVER, PAYMENT, STAFF))
        .relation(RelationDecl::new(MANAGES, STAFF, STAFF))
        .policy(
            RebacPolicy::new()
                .with_abilities(
                    Rights::NONE
                        .with(Ability::Custom(ASSESS))
                        .with(Ability::Custom(SIGN_OFF)),
                )
                .path(rule),
        )
        .build()
}

fn refuses_unopen_field(schema: Result<Schema, Error>, label: &str) {
    assert!(
        matches!(
            schema,
            Err(Error::Schema(reason)) if reason.contains("not open to every reader")
        ),
        "{label}: {:?}",
        schema.err()
    );
}

#[test]
fn a_hop_predicate_on_an_open_field_of_either_table_is_admitted() {
    schema_under(manager_approves(0)).expect("the staff row's open grade");
    schema_under(approvers_read_submitter(0)).expect("the payment's open amount");
}

#[test]
fn a_hop_predicate_on_a_placed_principals_withheld_field_is_refused() {
    refuses_unopen_field(schema_under(manager_approves(1)), "sensitive salary");
    refuses_unopen_field(schema_under(manager_approves(2)), "capability review");
}

#[test]
fn a_hop_predicate_on_an_ordinary_rows_withheld_field_is_refused() {
    refuses_unopen_field(schema_under(approvers_read_submitter(1)), "sensitive memo");
    refuses_unopen_field(schema_under(approvers_read_submitter(2)), "capability risk");
}
