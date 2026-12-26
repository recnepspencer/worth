//! The witness release rule of `proofs/lean/composition/witnessed_settlement`,
//! replayed through a recorded disclosure: every head Lean decided, judged by
//! production from the same grants and placements.

use worth_authz::{
    Ability, Audience, Authorizer, Disclosure, DisclosureReads, RebacPolicy, Rights,
};
use worth_id::ScopeKey;

use super::lean_conformance::{definition, numbers};
use super::world::{at, principal, row, settled, FactWorld, MAIN};

const RELEASE: &str =
    include_str!("../../../../proofs/lean/composition/witnessed_settlement/WitnessRelease.lean");
const READ: Rights = Rights::NONE.with(Ability::Read);

/// Witnesses 1 to 3 in the partitions of their numbers, settled into one row
/// for a reader of the partitions Lean grants, less the one revoked.
fn world(revoked: u64) -> FactWorld {
    let mut granted = numbers(definition(RELEASE, "grantedScopes"));
    granted.retain(|scope| *scope != revoked);
    let mut world = FactWorld::new();
    world.allow_scopes(principal(1), &[Ability::Read], &granted);
    world.settle(settled(0), &[1, 2, 3].map(|scope| row(scope, 1).entity()));
    world
}

fn head(placed: &[u64], stands: u64, revoked: u64) -> FactWorld {
    let mut world = world(revoked);
    for (witness, &scope) in (1..).zip(placed) {
        let to = (scope != 0).then(|| ScopeKey::__from_raw_storage(scope));
        world.move_to(row(witness, 1).entity(), to);
    }
    if stands == 0 {
        world.settled.clear();
    }
    world
}

#[test]
fn a_recorded_read_is_released_exactly_where_lean_releases_it() {
    let policy = RebacPolicy::new();
    let audience = Audience::new(principal(1), MAIN, at(0));
    let held = world(0);
    let reads = DisclosureReads::default();
    let access = Authorizer::new(&held, &policy)
        .access(audience)
        .expect("access");
    let shown = Disclosure::at_head(access).recording(&reads);
    assert!(shown.allows(settled(0), READ).expect("asked"));
    let heads = numbers(definition(RELEASE, "headVector"));
    let verdicts = numbers(definition(RELEASE, "verdictVector"));
    assert_eq!(heads.len() / 5, verdicts.len() / 2);
    for (case, verdict) in heads.chunks(5).zip(verdicts.chunks(2)) {
        let now = head(&case[..3], case[3], case[4]);
        let access = Authorizer::new(&now, &policy)
            .access(audience)
            .expect("access");
        let now = Disclosure::at_head(access);
        let released = verdict[1] == 1;
        assert_eq!(reads.still_allowed(&now).expect("judged"), released);
        let witnesses = reads.witnesses_still_allowed(&now).expect("judged");
        assert_eq!(witnesses, released, "{case:?}");
    }
}

#[test]
fn crossing_hidden_rows_never_confers_their_read_rights() {
    let lean = include_str!("../../../../proofs/lean/HostSoundness/ReadingDisclosure.lean");
    let policy = RebacPolicy::new();
    let audience = Audience::new(principal(1), MAIN, at(0));
    for count in numbers(definition(lean, "disclosureVector")) {
        let mut world = world(0);
        for i in 0..count {
            world.move_to(
                row(100 + i, 1).entity(),
                Some(ScopeKey::__from_raw_storage(100 + i)),
            );
        }
        let reads = DisclosureReads::default();
        let access = Authorizer::new(&world, &policy)
            .access(audience)
            .expect("access");
        let shown = Disclosure::at_head(access).recording(&reads);
        assert!(shown.allows(settled(0), READ).expect("visible"));
        for i in 0..count {
            assert!(!shown.allows(row(100 + i, 1), READ).expect("private"));
        }
        assert!(reads.witnesses_still_allowed(&shown).expect("release"));
    }
}

#[test]
fn fork_equivalence_uses_each_views_own_grant() {
    let lean = include_str!("../../../../proofs/lean/HostSoundness/ReadingDisclosure.lean");
    let policy = RebacPolicy::new();
    let audience = Audience::new(principal(1), MAIN, at(0));
    let disclosed = |granted| {
        let held = world(if granted == 1 { 0 } else { 1 });
        let access = Authorizer::new(&held, &policy)
            .access(audience)
            .expect("view access");
        Disclosure::at_head(access)
            .allows(row(1, 1), READ)
            .expect("row decision")
            .then_some(7)
    };
    let results: Vec<_> = numbers(definition(lean, "forkVector"))
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u64::from(disclosed(pair[0]) == disclosed(pair[1])))
        .collect();
    assert_eq!(results, [1, 0, 0, 1]);
}
