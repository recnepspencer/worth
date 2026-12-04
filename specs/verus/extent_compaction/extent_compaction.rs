//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/planning/inline_segment_plan.rs:141-184 sha256:07d9fa08cbade9db3009acfc45a4eb708e30e1166d9179dec20f6582305604e5
//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/allocation.rs:235-250 sha256:827ced81600d4f702d299d699c9d90c1c54155a9e49bad9ce2d1c635864cac89
//! proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/frame_payload.rs:62-88 sha256:6b292c7ec7360c6d0686478154d893e458187e9b1e3afa71cea212aad81d603e
//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/publication/member_writes.rs:173-220 sha256:d68860095b68eb07d7f77954bcda242673035f7d2d17f8c84fcc07cfef81dcf1
//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/free_ranges.rs:147-165 sha256:2cccb5285b85deacdd9b616e1c35377df171fb8fc1633ef9f1708163d4c7b7a4
//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/publication/wal_bytes.rs:1-102 sha256:74820a8fa17459ae51a04fa63939cb3e516f9f29c4ae1d9464201a2df6aa3eef
//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/publication/batch_capacity.rs:34-42 sha256:37e404ab42e52c9884ccbc9811ee7cb796b0168d4290dcc04ad19300669439d1
//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/allocation.rs:287-295 sha256:36922f0dd1928d9b7816c59b68bbf088e8e988d7d21089821ba763d3a5ea943e
//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/arena_evacuation.rs:114-154 sha256:764083e56e7daa755471f9b771d95f99d9b01aa665470521ac98a4d822241490

use vstd::prelude::*;

verus! {

spec fn envelope(page: nat, reused: nat) -> nat {
    903 + reused * (24 + page / 40 * 94)
}

spec fn record_bytes(page: nat, payload: nat, extent: bool) -> nat {
    if extent {
        let chunk = (page - 112) as nat;
        288 + payload + (payload + ((chunk - 1) as nat)) / chunk * 330
    } else {
        372 + payload + page
    }
}

spec fn batch_admitted(segment: nat, page: nat, reused: nat, used: nat, added: nat) -> bool {
    envelope(page, reused) + used + added <= segment
}

spec fn push_bytes(segment: nat, page: nat, reused: nat, used: nat, added: nat, other_limit_full: bool) -> nat {
    if other_limit_full || !batch_admitted(segment, page, reused, used, added) { added } else { used + added }
}

proof fn next_batch_fits(segment: nat, page: nat, reused: nat, used: nat, added: nat, other_limit_full: bool)
    requires batch_admitted(segment, page, reused, 0, added)
    ensures batch_admitted(segment, page, reused, 0, push_bytes(segment, page, reused, used, added, other_limit_full))
{
}

spec fn release_entries(maximum: nat) -> nat {
    (maximum - maximum / 2) as nat
}

spec fn starts_evacuation(maximum: nat, free: nat, holes: nat) -> bool {
    free >= (release_entries(maximum) + 1) / 2 && holes > 1
}

spec fn admits_isolated_release(maximum: nat, free: nat, reserved: nat) -> bool {
    free + 1 + reserved + maximum / 2 <= maximum
}

proof fn evacuation_precedes_deferral(maximum: nat, reserved: nat, holes: nat)
    requires
        (release_entries(maximum) + 1) / 2 + 1 + reserved <= release_entries(maximum),
        holes > 1,
    ensures
        starts_evacuation(maximum, (release_entries(maximum) + 1) / 2, holes),
        admits_isolated_release(maximum, (release_entries(maximum) + 1) / 2, reserved),
{
}

proof fn conformance_vectors()
    ensures
        envelope(16384, 0) == 903,
        envelope(16384, 1) == 39373,
        record_bytes(16384, 97, false) == 16853,
        record_bytes(16384, 16272, true) == 16890,
        record_bytes(16384, 16273, true) == 17221,
        !starts_evacuation(16, 3, 3),
        !starts_evacuation(16, 4, 1),
        starts_evacuation(16, 4, 4),
        admits_isolated_release(16, 4, 0),
        !admits_isolated_release(16, 8, 0),
{
    assert(record_bytes(16384, 16273, true) == 17221) by (compute);
    assert(record_bytes(16384, 16272, true) == 16890) by (compute);
    assert(envelope(16384, 1) == 39373) by (compute);
}

proof fn two_index_entries_per_reservation_fit(available: nat, reservations: nat)
    requires reservations <= available / 2
    ensures 2 * reservations <= available
{
}

spec fn copies_until_empty(unmoved: nat) -> nat
    decreases unmoved
{
    if unmoved == 0 { 0 } else { 1 + copies_until_empty((unmoved - 1) as nat) }
}

proof fn evacuation_makes_progress(unmoved: nat)
    ensures copies_until_empty(unmoved) == unmoved
    decreases unmoved
{
    if unmoved > 0 {
        evacuation_makes_progress((unmoved - 1) as nat);
    }
}

proof fn move_preserves_custody(unmoved: nat, displaced: nat)
    requires unmoved > 0
    ensures
        ((unmoved - 1) as nat) < unmoved,
        ((unmoved - 1) as nat) + (displaced + 1) == unmoved + displaced
{
}

}
