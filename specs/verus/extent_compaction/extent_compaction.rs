//! proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/frame_payload.rs:62-88 sha256:6b292c7ec7360c6d0686478154d893e458187e9b1e3afa71cea212aad81d603e
//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/planning/free_space_routing/successor/repack.rs:100-114 sha256:dd1c5e6f46a14a6c094d038600f179ea699687dc83a47603893710de561965a1
//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/extent_copy/adoption.rs:39-58 sha256:66992d396c8a0d7df59fe16fac29fafc30ea0912335af8060cd48f160b2fb2bb
//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/publication/member_writes.rs:157-176 sha256:efd70b3bb581fef72e2c4f57b9e6de23272df4ea6649b4662bcfa19e0da75e66
//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/free_ranges.rs:142-160 sha256:2cccb5285b85deacdd9b616e1c35377df171fb8fc1633ef9f1708163d4c7b7a4
//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/publication/wal_bytes.rs:1-95 sha256:d8c56055b013fcdc8f70604ccfd33cd5131436ac6e92b1ad89c8c4692ff25d65
//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/publication/batch_capacity.rs:36-42 sha256:6c7e0890c9b90274dbd0361267a21208e81bdd31c51a8ba4bc4d38d038179ea0
//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/allocation.rs:286-294 sha256:36922f0dd1928d9b7816c59b68bbf088e8e988d7d21089821ba763d3a5ea943e
//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/arena_evacuation.rs:119-159 sha256:764083e56e7daa755471f9b771d95f99d9b01aa665470521ac98a4d822241490

use vstd::prelude::*;

verus! {

spec fn batch_admitted(segment: nat, envelope: nat, used: nat, added: nat) -> bool {
    used + added <= (segment - envelope) as nat
}

proof fn admitted_wire_bytes_fit_segment(segment: nat, envelope: nat, used: nat, added: nat)
    requires envelope <= segment, batch_admitted(segment, envelope, used, added)
    ensures envelope + used + added <= segment
{
}

proof fn referenced_extent_batch_fits(
    segment: nat,
    envelope: nat,
    used: nat,
    fixed: nat,
    payload: nat,
    chunk_count: nat,
    chunk_header: nat,
    chunk_fields: nat,
)
    requires
        envelope <= segment,
        batch_admitted(segment, envelope, used,
            fixed + payload + chunk_count * (chunk_header + chunk_fields)),
    ensures
        envelope + used + fixed + payload + chunk_count * (chunk_header + chunk_fields) <= segment,
{
}

proof fn two_index_entries_per_reservation_fit(available: nat, reservations: nat)
    requires reservations <= available / 2
    ensures 2 * reservations <= available
{
}

proof fn extent_copy_ranges_fit(current: nat, new_arenas: nat, added: nat)
    requires added <= 1
    ensures current + new_arenas + added <= current + (new_arenas + 1)
{
}

proof fn extent_copy_allocation_covers_repack(peak: nat, page: nat)
    ensures peak <= peak + 3 * page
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
