//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/planning/inline_segment_plan.rs:151-193 sha256:8d2f5ea093028e71e46b85ca6f9e4b7ef46689f4bcdbb7c71d9c80560623d034
//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/allocation.rs:236-251 sha256:827ced81600d4f702d299d699c9d90c1c54155a9e49bad9ce2d1c635864cac89
//! proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/frame_payload.rs:59-114 sha256:224260793fedd9dc2b37db6f49dc0a03433ee403c7c45b897532453434ea04fa
//! proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/inline_page_gap.rs:13-15 sha256:c59b669aea830e3600785122d5ee2069d739b77ece039697d764c85ddd3019a4
//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/publication/member_writes.rs:179-226 sha256:e8bb1e20570154bcb67781f95fb87b918953b233cefbf17ce9aefe939110f49b
//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/free_ranges.rs:147-165 sha256:2cccb5285b85deacdd9b616e1c35377df171fb8fc1633ef9f1708163d4c7b7a4
//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/publication/wal_bytes.rs:1-101 sha256:203f96012b3b998c68adc7fb7b2d4594f0e4f2a6f9918859b6375962748cf1b8
//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/publication/batch_capacity.rs:34-42 sha256:37e404ab42e52c9884ccbc9811ee7cb796b0168d4290dcc04ad19300669439d1
//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/allocation.rs:288-296 sha256:36922f0dd1928d9b7816c59b68bbf088e8e988d7d21089821ba763d3a5ea943e
//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/arena_compaction/arena_evacuation.rs:113-154 sha256:75ad55c4db9a0dc4d2036b8228cf5466d5f60966c36298ff9dca1818053a6754

use vstd::prelude::*;

verus! {

spec fn envelope(page: nat, reused: nat) -> nat {
    843 + reused * (24 + page / 40 * 94)
}

spec fn record_bytes(page: nat, payload: nat, extent: bool) -> nat {
    if extent {
        let chunk = (page - 112) as nat;
        288 + payload + (payload + ((chunk - 1) as nat)) / chunk * 330
    } else {
        372 + payload + page
    }
}

spec fn inline_frame_bytes(page: nat, gap: nat) -> nat {
    if 16 <= gap && gap <= page { (page - gap) as nat + 8 } else { page }
}

proof fn inline_frame_fits_literal_budget(page: nat, gap: nat)
    ensures inline_frame_bytes(page, gap) <= page
{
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
        envelope(16384, 0) == 843,
        envelope(16384, 1) == 39313,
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
    assert(envelope(16384, 1) == 39313) by (compute);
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
