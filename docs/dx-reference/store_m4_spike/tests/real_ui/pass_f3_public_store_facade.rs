// Positive control (Family 3): public Store pin table & physical format facade compile cleanly.
use worth_store::physical_format::PhysicalExtentId;
use worth_store::pin_table::{RootPinDropPolicy, RootPinId, VolatileRootPinTable};

pub fn lawful_store_public_facade(extent: PhysicalExtentId) -> Option<RootPinId> {
    let table = VolatileRootPinTable::default();
    table
        .pin(extent.get(), None, RootPinDropPolicy::RefuseIfPinnedByChild, Vec::new())
        .ok()
}

fn main() {}
