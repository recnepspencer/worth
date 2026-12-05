//! proof-mirror: crates/worth-runtime-world/src/durability/codec/creation.rs:55-62 sha256:63fc56a1448d67ac9857f195c0cf9ee39bca0bafcad8ef3b08390701a930d753
//! proof-mirror: crates/worth-runtime-world/src/durability/checkpoint/image/root_selection.rs:39-41 sha256:21e9be5cfbf0dd85b6e10321801a2895720ce730465581d9829bf338c9824838
//! proof-mirror: crates/worth-runtime-world/src/identity/branch.rs:70-78 sha256:632d8e80e114d70f91f36fef75f4c9c4aa74f8a08dcb18fa74d0df804bea7f5a
//! proof-mirror: crates/worth-runtime-world/src/durability/artifact/creation.rs:99-100 sha256:a77e232bc649201fecf5cd1d8058e6c9a6f9a18e1507c8378351d95819b49bd8
//! proof-mirror: crates/worth-runtime-world/src/branch/reference_cell/successor_validation.rs:31-33 sha256:fad4ff334552ca0cb3bc7fc381e4183ecb6d8ea963dfdcc60a754deb318b3626
//! proof-mirror: crates/worth-runtime-world/src/durability/readmission/open.rs:16-38 sha256:9be38afccd560df148266a3b110f35f245436489c5d0845be15f9df299c1a003
//! proof-mirror: crates/worth-runtime-world/src/durability/readmission/journal.rs:270-274 sha256:5c9f487a94a4ae2535e5430c529f792b0b153e58740edbebb7cc5011ba0dcdff
//!
//! World reference and recovery transitions after the owners supply the exact
//! selected commit, its first parent, and the admitted journal disposition.
use vstd::prelude::*;

verus! {

fn fork_generation(source: u64) -> (destination: Option<u64>)
    ensures
        destination.is_none() <==> source == u64::MAX,
        destination.is_some() ==> destination.unwrap() as int == source as int + 1,
{
    source.checked_add(1)
}

fn fast_forward(current: u64, first_parent: Option<u64>) -> (admitted: bool)
    ensures admitted <==> first_parent == Some(current),
{
    match first_parent {
        Some(parent) => parent == current,
        None => false,
    }
}

/// World keeps the current root on a stale comparison, a self-selection,
/// or a durable movement with no acknowledged outcome.
fn adopt_root(current: u64, expected: u64, candidate: u64, acknowledged: bool)
    -> (selected: u64)
    ensures
        selected != current <==> acknowledged && current == expected && candidate != current,
        selected != current ==> selected == candidate,
{
    if acknowledged && current == expected && candidate != current {
        candidate
    } else {
        current
    }
}

/// Decode parent custody from the typed marker and the actual source.
fn gesture_parent(recorded_gesture: bool, source: u64) -> (parent: Option<u64>)
    ensures
        parent.is_some() <==> recorded_gesture,
        parent.is_some() ==> parent.unwrap() == source,
{
    if recorded_gesture { Some(source) } else { None }
}

enum Disposition {
    Open,
    Continued,
    Released,
}

fn reclaim_expected(
    published: bool,
    disposition: Disposition,
    expected: u64,
) -> (reclaim: Option<u64>)
    ensures
        reclaim.is_none() <==> published || disposition == Disposition::Released,
        reclaim.is_some() ==> reclaim.unwrap() == expected,
{
    match (published, disposition) {
        (true, _) | (_, Disposition::Released) => None,
        (false, _) => Some(expected),
    }
}

fn record_release(disposition: Disposition) -> (next: Option<Disposition>)
    ensures
        next.is_some() <==> disposition == Disposition::Open,
        next.is_some() ==> next.unwrap() == Disposition::Released,
{
    match disposition {
        Disposition::Open => Some(Disposition::Released),
        Disposition::Continued | Disposition::Released => None,
    }
}

fn reopened_release_cannot_reclaim_twice(expected: u64) {
    let terminal = record_release(Disposition::Open).unwrap();
    assert(terminal == Disposition::Released);
    let reclaim = reclaim_expected(false, Disposition::Released, expected);
    let repeated = record_release(terminal);
    assert(reclaim.is_none());
    assert(repeated.is_none());
}

}
