use worth_query_decl::{WorthAction, WorthEntity};
use worth_query_decl::lowering::{WorthAction, WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "acme.reading")]
pub struct Reading {
    pub sensor: u32,
}

#[derive(WorthAction)]
#[worth(name = "acme.upload", writes(Reading))]
pub struct Upload {
    pub payload: Vec<u8>,
}

fn main() {}
