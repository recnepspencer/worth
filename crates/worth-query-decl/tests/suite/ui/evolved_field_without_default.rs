use worth_query_decl::WorthBinaryValue;

#[derive(WorthBinaryValue)]
#[worth(namespace = "acme.sensor")]
pub struct Sensor {
    pub serial: u32,
}

#[derive(WorthBinaryValue)]
#[worth(namespace = "acme.reading", version = 2)]
pub struct Reading {
    pub celsius: i32,
    #[worth(since = 2)]
    pub sensor: Sensor,
}

fn main() {}
