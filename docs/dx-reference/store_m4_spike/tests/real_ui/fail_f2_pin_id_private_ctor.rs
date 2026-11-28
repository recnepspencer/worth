// Family 2: PinId inner ordinal field is private (cannot be constructed via struct literal).
use worth_runtime_world::facade::PinId;

pub fn forge_pin_id() -> PinId {
    PinId { 0: 7 }
}

fn main() {}
