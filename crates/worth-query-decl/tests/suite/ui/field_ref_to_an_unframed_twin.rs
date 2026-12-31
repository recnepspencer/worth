use worth_query_decl::{WorthBinaryValue, WorthEntity};
use worth_query_decl::lowering::{FieldRef, WorthEntity};

#[derive(WorthBinaryValue)]
#[worth(name = "acme.reading", version = 2)]
pub struct Reading {
    pub celsius: i32,
    #[worth(since = 2)]
    pub humidity: u8,
}

/// `Reading`'s namespace, version and fields, without its evolution.
#[derive(WorthBinaryValue)]
#[worth(name = "acme.reading", version = 2)]
pub struct Twin {
    pub celsius: i32,
    pub humidity: u8,
}

#[derive(WorthEntity)]
#[worth(name = "acme.sensor")]
pub struct Sensor {
    pub reading: Reading,
}

// The twin writes the same bytes under the same wire tag but does not
// evolve, so it cannot name the field and reach a byte comparison.
const TWIN: FieldRef<Sensor, Twin> = FieldRef::new(0);

fn main() {
    let _ = TWIN;
}
