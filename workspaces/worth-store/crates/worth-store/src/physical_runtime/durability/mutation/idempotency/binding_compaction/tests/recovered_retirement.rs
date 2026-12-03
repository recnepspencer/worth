//! Recovered WAL-bound bindings retire only when the checkpoint covers them,
//! their lease has expired, no drop manifest pins them, and every other
//! non-terminal member of their durability group retires with them. Live
//! WAL-bound bindings never retire, whatever their LSN.

use std::num::NonZeroU64;

use super::*;
use crate::physical_runtime::durability::mutation::idempotency::persisted_binding::tests::fixture::group_member;
use crate::physical_runtime::durability::mutation::idempotency::registry::PhysicalMutationBindingBasis;
use crate::physical_runtime::durability::mutation::idempotency::test_support::{
    fixture_with_limits, RegistryFixture,
};
use crate::physical_runtime::durability::mutation::idempotency::{
    PersistedPhysicalMutationAttemptBinding, PhysicalMutationIdempotencyKey,
    PhysicalMutationIdempotencyRuntimeOwner,
};

const COVERING_CUTOFF: u64 = 100;
/// `idempotency_policy` retains leases for four generations.
const PAST_EVERY_LEASE: usize = 6;

fn issue_at(
    fixture: &mut RegistryFixture,
    generation: u64,
    material: [u8; 32],
) -> PhysicalMutationIdempotencyKey {
    fixture
        .registry
        .set_namespace_durable_generation_for_test(generation);
    fixture
        .registry
        .issue_key(PhysicalMutationIdempotencyMaterial::new(material))
        .unwrap()
}

fn basis(binding: &PersistedPhysicalMutationAttemptBinding) -> PhysicalMutationBindingBasis {
    PhysicalMutationBindingBasis::new(
        binding.key().clone(),
        binding.fingerprint(),
        binding.mutation(),
    )
}

fn insert_wal_bound(
    fixture: &mut RegistryFixture,
    persisted: PersistedPhysicalMutationAttemptBinding,
    recovered: bool,
) {
    fixture.registry.bindings.insert(
        persisted.key().identity(),
        PhysicalMutationIdempotencyBindingState::WalBound {
            basis: basis(&persisted),
            persisted,
            recovered,
        },
    );
}

/// Commits one compaction and returns the retained binding count, checking
/// that the prepared count, the emitted records, and the retained registry
/// all agree on the same retirement decision.
fn compact(fixture: &mut RegistryFixture, pins: SelectedBlobManifestPins) -> usize {
    let checkpoint = PhysicalCheckpointIdentity::new(fixture.store, NonZeroU64::MIN);
    let pending = fixture
        .registry
        .prepare_binding_compaction(checkpoint, COVERING_CUTOFF, pins, u64::MAX)
        .unwrap();
    let mut emitted = 0_u64;
    pending
        .for_each_record(&fixture.registry, |_| {
            emitted += 1;
            Ok::<_, std::convert::Infallible>(())
        })
        .unwrap();
    let written = pending
        .apply_commit(&mut fixture.registry)
        .unwrap()
        .binding_count();
    assert_eq!(emitted, written);
    assert_eq!(fixture.registry.bindings.len() as u64, written);
    fixture.registry.bindings.len()
}

fn unpinned() -> SelectedBlobManifestPins {
    SelectedBlobManifestPins::empty_for_test()
}

#[test]
fn mixed_expiry_recovered_wal_group_retires_together_once_every_member_lease_expires() {
    let mut fixture = fixture(4);
    let first = issue_at(&mut fixture, 1, [61; 32]);
    let second = issue_at(&mut fixture, 2, [62; 32]);
    let group = [63; 32];
    let first_member = group_member(&fixture, first.clone(), 61, 10, group, (1, 2));
    let second_member = group_member(&fixture, second.clone(), 62, 11, group, (2, 2));
    insert_wal_bound(&mut fixture, first_member, true);
    insert_wal_bound(&mut fixture, second_member, true);
    let mut saw_only_first_expired = false;
    loop {
        let next = fixture.registry.generation.checked_successor().unwrap();
        let first_expired = first.lease().is_expired_at(next);
        let second_expired = second.lease().is_expired_at(next);
        let retained = compact(&mut fixture, unpinned());
        if second_expired {
            assert!(first_expired);
            assert_eq!(retained, 0, "the whole group retires together");
            break;
        }
        saw_only_first_expired |= first_expired;
        assert_eq!(retained, 2, "one unexpired member keeps the whole group");
    }
    assert!(saw_only_first_expired);
    fixture.media.close();
}

#[test]
fn recovered_wal_group_with_a_rebuilt_unresolved_member_is_never_partially_retired() {
    let mut fixture = fixture(4);
    let first = issue_at(&mut fixture, 1, [64; 32]);
    let second = issue_at(&mut fixture, 1, [65; 32]);
    let group = [66; 32];
    let first_member = group_member(&fixture, first, 64, 10, group, (1, 2));
    let second_member = group_member(&fixture, second, 65, 11, group, (2, 2));
    insert_wal_bound(&mut fixture, first_member, true);
    fixture.registry.bindings.insert(
        second_member.key().identity(),
        PhysicalMutationIdempotencyBindingState::RebuiltUnresolved {
            basis: basis(&second_member),
            prior: RebuiltPhysicalMutationBindingState::GroupSealed(second_member.group()),
        },
    );
    for _ in 0..PAST_EVERY_LEASE {
        assert_eq!(compact(&mut fixture, unpinned()), 2);
    }
    fixture
        .registry
        .record_recovered_wal_binding(second_member)
        .unwrap();
    assert_eq!(
        compact(&mut fixture, unpinned()),
        0,
        "once every member is recovered WAL-bound, the group retires whole"
    );
    fixture.media.close();
}

#[test]
fn manifest_pinned_recovered_original_drop_binding_retires_only_once_unpinned() {
    let mut fixture = fixture(4);
    let (store, attempt) = (fixture.store.bytes(), [67; 16]);
    let key = issue_at(&mut fixture, 1, manifest_pin::drop_material(store, attempt));
    let member = group_member(&fixture, key.clone(), 67, 10, [68; 32], (1, 1));
    insert_wal_bound(&mut fixture, member, true);
    for _ in 0..PAST_EVERY_LEASE {
        let pinned = SelectedBlobManifestPins::one_for_test(store, attempt);
        assert_eq!(
            compact(&mut fixture, pinned),
            1,
            "the drop manifest pins it"
        );
    }
    let next = fixture.registry.generation.checked_successor().unwrap();
    assert!(key.lease().is_expired_at(next));
    assert_eq!(compact(&mut fixture, unpinned()), 0);
    fixture.media.close();
}

#[test]
fn live_wal_binding_at_a_recovered_lsn_survives_compaction_past_its_lease() {
    let mut fixture = fixture(4);
    let recovered = issue_at(&mut fixture, 1, [69; 32]);
    let live = issue_at(&mut fixture, 1, [70; 32]);
    let recovered_member = group_member(&fixture, recovered, 69, 10, [71; 32], (1, 1));
    let live_member = group_member(&fixture, live.clone(), 70, 10, [72; 32], (1, 1));
    insert_wal_bound(&mut fixture, recovered_member, true);
    insert_wal_bound(&mut fixture, live_member, false);
    for _ in 0..PAST_EVERY_LEASE {
        compact(&mut fixture, unpinned());
    }
    assert_eq!(fixture.registry.bindings.len(), 1);
    assert!(matches!(
        fixture.registry.bindings.get(&live.identity()),
        Some(PhysicalMutationIdempotencyBindingState::WalBound {
            recovered: false,
            ..
        })
    ));
    fixture.media.close();
}

#[test]
fn saturated_reopened_registry_of_recovered_wal_bindings_requests_a_checkpoint() {
    for (recovered, admitted) in [(true, 1), (false, 0)] {
        let mut fixture = fixture_with_limits(4, 2);
        for payload in [73, 74] {
            let key = issue_at(&mut fixture, 1, [payload; 32]);
            let member = group_member(&fixture, key, payload, 10, [payload; 32], (1, 1));
            insert_wal_bound(&mut fixture, member, recovered);
        }
        let owner =
            PhysicalMutationIdempotencyRuntimeOwner::from_rebuilt_registry(fixture.registry);
        assert_eq!(
            owner.binding_counts(),
            (2, admitted),
            "recovered: {recovered}"
        );
        fixture.media.close();
    }
}

#[test]
fn recovered_unsealed_binding_retires_at_lease_expiry() {
    let mut fixture = fixture(4);
    let key = issue_at(&mut fixture, 1, [75; 32]);
    let member = group_member(&fixture, key.clone(), 75, 10, [76; 32], (1, 1));
    fixture.registry.bindings.insert(
        key.identity(),
        PhysicalMutationIdempotencyBindingState::RebuiltUnresolved {
            basis: basis(&member),
            prior: RebuiltPhysicalMutationBindingState::Unsealed,
        },
    );
    for _ in 0..PAST_EVERY_LEASE {
        let next = fixture.registry.generation.checked_successor().unwrap();
        let expired = key.lease().is_expired_at(next);
        assert_eq!(compact(&mut fixture, unpinned()), usize::from(!expired));
    }
    fixture.media.close();
}

#[test]
fn expired_rebuilt_unsealed_binding_stays_while_its_manifest_pins_it() {
    let mut fixture = fixture(4);
    let (store, attempt) = (fixture.store.bytes(), [77; 16]);
    let key = issue_at(&mut fixture, 1, manifest_pin::drop_material(store, attempt));
    let member = group_member(&fixture, key.clone(), 77, 10, [78; 32], (1, 1));
    fixture.registry.bindings.insert(
        key.identity(),
        PhysicalMutationIdempotencyBindingState::RebuiltUnresolved {
            basis: basis(&member),
            prior: RebuiltPhysicalMutationBindingState::Unsealed,
        },
    );
    for _ in 0..PAST_EVERY_LEASE {
        assert_eq!(
            compact(
                &mut fixture,
                SelectedBlobManifestPins::one_for_test(store, attempt)
            ),
            1
        );
    }
    let next = fixture.registry.generation.checked_successor().unwrap();
    assert!(key.lease().is_expired_at(next));
    assert_eq!(compact(&mut fixture, unpinned()), 0);
    fixture.media.close();
}
