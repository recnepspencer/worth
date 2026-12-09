//! A relation-implied conflict of interest withholds abilities even where
//! every grant and relationship is valid on its own, and is reported only
//! to an audience that holds the baseline rights.

use worth_authz::{
    Ability, Audience, Authorizer, Decision, DenialReason, Disclosure, FieldPolicy, GrantTarget,
    PartitionAccess, RebacPolicy, RelationKind, Rights, RowShape,
};
use worth_value::Value;

use super::counting_facts::{CountingFacts, Voucher};
use super::world::{at, principal, rights, row, FactWorld, MAIN};

const AUTHORED_BY: RelationKind = RelationKind::new(40);

fn policy() -> RebacPolicy {
    RebacPolicy::new().deny_on_relation(
        AUTHORED_BY,
        rights(&[Ability::Approve, Ability::ReadSensitive]),
    )
}

/// A paper (row 1/1) authored by alice (1) and by a committee (10) carol (3)
/// belongs to; reviewers alice, bob (2) and carol may read and approve.
/// Dave (4) is an author with no grant at all.
fn world() -> FactWorld {
    let mut world = FactWorld::new();
    let paper = row(1, 1).entity();
    world
        .relate_through(paper, AUTHORED_BY, principal(1))
        .relate_through(paper, AUTHORED_BY, principal(10))
        .relate_through(paper, AUTHORED_BY, principal(4))
        .join(principal(3), principal(10));
    let reviewing = [Ability::Read, Ability::Approve, Ability::ReadSensitive];
    for reviewer in [1, 2, 3] {
        world.allow(
            principal(reviewer),
            &reviewing,
            GrantTarget::Scope(row(1, 1).scope()),
        );
    }
    world
}

fn check(facts: &CountingFacts<'_>, who: u64, ability: Ability) -> Decision {
    let policy = policy();
    Authorizer::new(facts, &policy)
        .access(Audience::new(principal(who), MAIN, at(0)))
        .expect("access")
        .check(ability, row(1, 1))
        .expect("decision")
}

#[test]
fn an_author_cannot_approve_even_with_a_valid_allow() {
    let world = world();
    for voucher in [Voucher::Unknown, Voucher::Claim(false)] {
        let facts = CountingFacts::new(&world, voucher);
        let conflicted = Decision::Denied(DenialReason::ConflictOfInterest);
        assert_eq!(
            check(&facts, 1, Ability::Approve),
            conflicted,
            "{voucher:?}"
        );
        assert_eq!(
            check(&facts, 3, Ability::Approve),
            conflicted,
            "through the committee"
        );
        assert_eq!(
            check(&facts, 1, Ability::Read),
            Decision::Allowed,
            "read is not withheld"
        );
        assert_eq!(
            check(&facts, 2, Ability::Approve),
            Decision::Allowed,
            "bob is no author"
        );
    }
}

#[test]
fn an_author_without_baseline_rights_hears_only_not_granted() {
    let world = world();
    for voucher in [Voucher::Unknown, Voucher::Claim(false)] {
        let facts = CountingFacts::new(&world, voucher);
        assert_eq!(
            check(&facts, 4, Ability::Approve),
            Decision::Denied(DenialReason::NotGranted),
            "{voucher:?}: the conflict's existence does not leak"
        );
    }
}

#[test]
fn a_conflict_withholds_rights_and_fields_in_projection() {
    let (world, policy) = (world(), policy());
    let access = Authorizer::new(&world, &policy)
        .access(Audience::new(principal(1), MAIN, at(0)))
        .expect("access");
    assert_eq!(
        access.rights_on_row(row(1, 1)).expect("rights"),
        rights(&[Ability::Read])
    );
    let shape = RowShape::new([FieldPolicy::Open, FieldPolicy::Sensitive]);
    let seen = Disclosure::at_head(access)
        .project(row(1, 1), &shape, &[Value::Int(1), Value::Int(2)])
        .expect("projection")
        .expect("visible");
    assert!(
        seen.influence_bit(0) && !seen.influence_bit(1),
        "the author's review score is withheld"
    );
}

#[test]
fn a_partition_under_a_conflict_rule_is_decided_row_by_row() {
    let (world, policy) = (world(), policy());
    let access = Authorizer::new(&world, &policy)
        .access(Audience::new(principal(2), MAIN, at(0)))
        .expect("access");
    let scope = row(1, 1).scope();
    assert_eq!(
        access.partition_access(scope, rights(&[Ability::Approve])),
        PartitionAccess::PerRow
    );
    assert_eq!(
        access.partition_access(scope, rights(&[Ability::Read])),
        PartitionAccess::Whole
    );
}

#[test]
fn rules_on_one_relation_accumulate() {
    let policy = RebacPolicy::new()
        .deny_on_relation(AUTHORED_BY, rights(&[Ability::Approve]))
        .deny_on_relation(AUTHORED_BY, rights(&[Ability::Merge]));
    let expected: Rights = rights(&[Ability::Approve, Ability::Merge]);
    assert_eq!(policy.conflict_rules(), &[(AUTHORED_BY, expected)]);
}
