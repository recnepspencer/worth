//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/allocation/batch_reservation.rs:52-63 sha256:a8187e93fa73aa38f28009adcc92b849c677af564cf8ffbe818be22ac70bc533
//! proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/allocation.rs:338-347 sha256:cfc16f20911f70d3462e2a04443abc9d120b2770cc14577293d3bc3c272794c7
use vstd::prelude::*;

verus! {

/// Mirrors the allocator's checked addition under its exclusive range claim.
pub fn required_entries(occupied: usize, extents: usize, fresh_tails: usize) -> (result: Option<usize>)
    ensures
        match result {
            Some(count) => count as int == occupied as int + extents as int + fresh_tails as int,
            None => occupied as int + extents as int + fresh_tails as int > usize::MAX,
        },
{
    match occupied.checked_add(extents) {
        Some(entries) => entries.checked_add(fresh_tails),
        None => None,
    }
}

pub fn batch_fits(occupied: usize, extents: usize, fresh_tails: usize, maximum: usize) -> (fits: bool)
    ensures
        fits == (occupied as int + extents as int + fresh_tails as int <= maximum as int),
        fits && extents != 0 ==> occupied < maximum,
        fits ==> extents as int + fresh_tails as int <= maximum as int - occupied as int,
{
    match required_entries(occupied, extents, fresh_tails) {
        Some(required) => required <= maximum,
        None => false,
    }
}

} // verus!
