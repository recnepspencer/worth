#[path = "../compile_fences/checks.rs"]
mod checks;
use checks::*;
use worth_query_decl::EntityRef;
use worth_query_host::PinnedSnapshot;

/// A carton is not the bin that is counted.
fn entity(pin: &PinnedSnapshot<Bins>, carton: EntityRef<Carton>) {
    let _ = pin.check::<CheckCount>(carton);
}

/// Another grouping of the same cartons makes other lots.
fn group(pin: &PinnedSnapshot<Bins>, bin: EntityRef<Bin>) {
    let _ = pin.check::<CheckLot>(&worth_query_decl::lowering::GroupRef::<OtherLots>::new(bin, (7,)));
}

/// An output that is not a verdict concludes nothing.
fn output(pin: &PinnedSnapshot<Bins>, bin: EntityRef<Bin>) {
    let _ = pin.check::<Weight>(bin);
}

fn main() {}

use worth_query_host::SnapshotRead;
