use worth_query_decl::{WorthAction, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "acme.reading")]
pub struct Reading {
    pub sensor: u32,
}

#[derive(WorthAction)]
#[worth(action = "acme.upload", writes(Reading))]
pub struct Upload {
    pub payload: Vec<u8>,
}

fn main() {}
