//! Nothing a flight of `OnceFlightTable` lands ages, so its table takes no clock. The
//! lawful twin is `ui/lawful/clocked_look_on_aged.rs`.

use worth_signal::{Error, FlightLook, OnceFlightTable, Tick};

fn look(table: &mut OnceFlightTable<u8, i64, u32>) -> Result<FlightLook<u8, i64>, Error> {
    table.look(&1, Tick::new(5), &|_| true)
}

fn main() {
    let _ = look;
}
