//! A branch grant opens the branch, never its rows: entering and committing
//! (and even read and write) on a branch disclose and permit nothing on a
//! scope the audience holds no grant on, while a deny on the branch still
//! withholds its rights from every row of it.

use worth_authz::{
    Ability, Audience, Authorizer, BranchAuthorization, BranchProtection, Decision, DenialReason,
    Disclosure, Error, FieldPolicy, GrantTarget, PartitionAccess, RebacPolicy, RowShape,
    WriteRequest,
};
use worth_id::ScopeKey;
use worth_value::Value;

use super::counting_facts::{CountingFacts, Voucher};
use super::world::{at, principal, rights, row, FactWorld, MAIN};

const PUBLIC: u64 = 1;
const CONFIDENTIAL: u64 = 2;

/// A contractor (1) holding every built-in right on main itself and read and
/// write on the public scope only.
fn contractor() -> FactWorld {
    let mut world = FactWorld::new();
    world.allow(principal(1), &Ability::ALL, GrantTarget::Branch(MAIN));
    world.allow_scopes(principal(1), &[Ability::Read, Ability::Write], &[PUBLIC]);
    world
}

fn audience() -> Audience {
    Audience::new(principal(1), MAIN, at(0))
}

#[test]
fn branch_grants_disclose_no_row_of_an_ungranted_scope() {
    let world = contractor();
    let policy = RebacPolicy::new();
    for voucher in [Voucher::Unknown, Voucher::Honest] {
        let facts = CountingFacts::new(&world, voucher);
        let access = Authorizer::new(&facts, &policy)
            .access(audience())
            .expect("access");
        let secret = row(CONFIDENTIAL, 1);
        assert_eq!(access.rights_on_row(secret), Ok(worth_authz::Rights::NONE));
        for ability in [Ability::Read, Ability::Write, Ability::ReadSensitive] {
            assert_eq!(
                access.check(ability, secret),
                Ok(Decision::Denied(DenialReason::NotGranted)),
                "{ability} on {voucher:?}"
            );
        }
        assert_eq!(
            access.rights_on_row(row(PUBLIC, 1)),
            Ok(rights(&[Ability::Read, Ability::Write]))
        );
        assert!(access.check_branch(Ability::Enter, MAIN).is_allowed());
        assert!(access.check_branch(Ability::Commit, MAIN).is_allowed());
        let reading = rights(&[Ability::Read]);
        let disclosure = Disclosure::at_head(access);
        assert_eq!(
            disclosure.partition_access(ScopeKey::__from_raw_storage(CONFIDENTIAL), reading),
            PartitionAccess::PerRow,
            "a branch allow never makes a scope whole"
        );
        let shape = RowShape::new([FieldPolicy::Open]);
        assert_eq!(
            disclosure.project(secret, &shape, &[Value::Int(1)]),
            Ok(None)
        );
    }
}

#[test]
fn committing_on_a_branch_writes_no_row_of_an_ungranted_scope() {
    let world = contractor();
    let governance = BranchAuthorization::all_from(RebacPolicy::new());
    let open = BranchProtection::open();
    let rows = [row(PUBLIC, 1), row(CONFIDENTIAL, 1)];
    assert_eq!(
        governance
            .authorize_write(&world, &WriteRequest::new(audience(), open, &rows))
            .err(),
        Some(Error::RowsOutOfReach {
            ability: Ability::Write,
            branch: MAIN,
            unreachable: 1
        })
    );
    let public = [row(PUBLIC, 1)];
    assert!(governance
        .authorize_write(&world, &WriteRequest::new(audience(), open, &public))
        .is_ok());
    let mut uncommitted = FactWorld::new();
    uncommitted.allow_scopes(principal(1), &[Ability::Write], &[PUBLIC]);
    uncommitted.allow(principal(1), &[Ability::Enter], GrantTarget::Branch(MAIN));
    assert_eq!(
        governance
            .authorize_write(&uncommitted, &WriteRequest::new(audience(), open, &public))
            .err(),
        Some(Error::MissingRight {
            principal: principal(1),
            ability: Ability::Commit,
            target: GrantTarget::Branch(MAIN),
        }),
        "a row grant writes nothing without commit on the branch"
    );
}

#[test]
fn revoking_the_scope_grant_hides_every_row_but_leaves_the_branch_open() {
    let mut world = FactWorld::new();
    world.allow(principal(1), &[Ability::Enter], GrantTarget::Branch(MAIN));
    let public = world.allow(
        principal(1),
        &[Ability::Read],
        GrantTarget::Scope(ScopeKey::__from_raw_storage(PUBLIC)),
    );
    let policy = RebacPolicy::new();
    let decide = |world: &FactWorld| {
        let access = Authorizer::new(world, &policy)
            .access(audience())
            .expect("access");
        (
            access
                .check(Ability::Read, row(PUBLIC, 1))
                .expect("decision"),
            access.check_branch(Ability::Enter, MAIN),
        )
    };
    assert_eq!(decide(&world), (Decision::Allowed, Decision::Allowed));
    world.revoke(public);
    assert_eq!(
        decide(&world),
        (
            Decision::Denied(DenialReason::NotGranted),
            Decision::Allowed
        ),
        "the branch still opens, empty"
    );
}

#[test]
fn a_deny_on_the_branch_still_withholds_from_every_row() {
    let mut world = contractor();
    world.deny(principal(1), &[Ability::Write], GrantTarget::Branch(MAIN));
    let policy = RebacPolicy::new();
    for voucher in [Voucher::Unknown, Voucher::Claim(false)] {
        let facts = CountingFacts::new(&world, voucher);
        let access = Authorizer::new(&facts, &policy)
            .access(audience())
            .expect("access");
        assert_eq!(
            access.check(Ability::Write, row(PUBLIC, 1)),
            Ok(Decision::Denied(DenialReason::ExplicitDeny)),
            "{voucher:?}"
        );
        assert_eq!(
            access.rights_on_row(row(PUBLIC, 1)),
            Ok(rights(&[Ability::Read]))
        );
        assert_eq!(
            Disclosure::at_head(access).partition_access(
                ScopeKey::__from_raw_storage(PUBLIC),
                rights(&[Ability::Write])
            ),
            PartitionAccess::Hidden
        );
    }
}

#[test]
fn an_emergency_grant_on_another_branch_opens_it_from_nowhere() {
    let other = worth_id::BranchId::new(7);
    let mut world = FactWorld::new();
    world.push(
        worth_authz::Grant::allow(
            super::world::grant_id(1),
            principal(1),
            rights(&[Ability::Enter]),
            GrantTarget::Branch(other),
        )
        .emergency(MAIN),
    );
    let policy = RebacPolicy::new();
    let enter = |on| {
        Authorizer::new(&world, &policy)
            .access(Audience::new(principal(1), on, at(0)))
            .expect("access")
            .check_branch(Ability::Enter, other)
    };
    for on in [MAIN, other] {
        assert_eq!(
            enter(on),
            Decision::Denied(DenialReason::NotGranted),
            "glass broken on main elevates nothing on another branch, seen from {on:?}"
        );
    }
}

#[test]
fn coverage_refuses_possible_policy_denials_without_walking_even_an_empty_graph() {
    use super::world::PARENT;
    use worth_authz::{Hop, PathRule};
    let mut world = contractor();
    world.allow_scopes(principal(1), &[Ability::ReadSensitive], &[PUBLIC]);
    let facts = CountingFacts::new(&world, Voucher::Unknown);
    let certify = |policy: RebacPolicy| {
        Authorizer::new(&facts, &policy)
            .access(audience())
            .expect("access")
            .has_unrestricted_read_disclosure(true, true)
    };
    assert!(certify(RebacPolicy::new().inherit_through(PARENT)));
    let read = rights(&[Ability::Read]);
    assert!(!certify(RebacPolicy::new().deny_on_relation(PARENT, read)));
    let path = PathRule::deny(read).hop(Hop::out(PARENT));
    assert!(!certify(RebacPolicy::new().path(path)));
    assert_eq!(facts.expansions(), (0, 0));
}

#[test]
fn a_windowed_entity_deny_precludes_coverage_exactly_when_it_hides_the_row() {
    use super::world::grant_id;
    let mut world = contractor();
    let row = row(PUBLIC, 1);
    world.push(
        worth_authz::Grant::deny(
            grant_id(20),
            principal(1),
            rights(&[Ability::Read]),
            GrantTarget::Entity(row.entity()),
        )
        .starting_at(at(3))
        .expiring_at(at(6)),
    );
    let policy = RebacPolicy::new().inherit_through(super::world::PARENT);
    for (time, visible) in [(2, true), (3, false), (6, true)] {
        let facts = CountingFacts::new(&world, Voucher::Unknown);
        let access = Authorizer::new(&facts, &policy)
            .access(audience().as_of(at(time)))
            .expect("access");
        assert_eq!(
            access.has_unrestricted_read_disclosure(false, false),
            visible
        );
        assert_eq!(facts.expansions(), (0, 0));
        assert_eq!(facts.grant_reads_of(GrantTarget::Entity(row.entity())), 0);
        assert_eq!(
            access
                .check(Ability::Read, row)
                .expect("decision")
                .is_allowed(),
            visible
        );
    }
}

#[test]
fn plugin_forbidden_rights_derives_every_admin_branch_lifecycle_right() {
    use worth_authz::{plugin_forbidden_rights, Rights};
    let forbidden = plugin_forbidden_rights();
    assert_eq!(
        forbidden,
        Rights::BRANCH_LIFECYCLE.without(Rights::of(&[Ability::Enter, Ability::Commit]))
    );
    for ability in Ability::ALL {
        let expected =
            ability.is_branch_lifecycle() && !matches!(ability, Ability::Enter | Ability::Commit);
        assert_eq!(
            forbidden.contains(ability),
            expected,
            "mismatch for {ability:?}"
        );
    }
}
