use worth_signal::{Aged, Error, FlightLook, FlightTable, Tick};

fn look(table: &mut FlightTable<u8, i64, Aged>) -> Result<FlightLook<u8, i64>, Error> {
    table.look(&1, Tick::new(5), &|_| true)
}

fn main() {
    let _ = look;
}
