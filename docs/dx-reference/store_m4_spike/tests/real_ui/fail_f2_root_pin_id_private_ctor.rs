// Family 2: RootPinId inner ordinal field is private (cannot be constructed via struct literal).
use worth_store::pin_table::RootPinId;

pub fn forge_root_pin_id() -> RootPinId {
    RootPinId { 0: 7 }
}

fn main() {}
