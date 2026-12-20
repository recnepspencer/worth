use worth_query_decl::{FieldRef, WorthBinaryValue, WorthSchema};

#[derive(WorthBinaryValue)]
#[worth(namespace = "acme.gauge", version = 2)]
pub struct Gauge<T> {
    pub reading: T,
    #[worth(since = 2)]
    pub serial: u8,
}

#[derive(WorthSchema)]
#[worth(entity = "acme.panel")]
pub struct Panel {
    pub gauge: Option<Gauge<u16>>,
}

// `Gauge<u32>` shares `Gauge<u16>`'s lineage, not its identity.
const WRONG: FieldRef<Panel, Option<Gauge<u32>>> = FieldRef::new(0);

fn main() {
    let _ = WRONG;
}
