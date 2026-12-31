use worth_query_decl::{WorthRecord, WorthEntity};
use worth_query_decl::lowering::{WorthRecord, WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "acme.door", one_of(state = [Open, Audit]))]
pub struct Door {
    pub number: u32,
}

#[derive(WorthRecord)]
#[worth(name = "acme.open", aspect_of = Door)]
pub struct Open {
    pub since: u32,
}

#[derive(WorthRecord)]
#[worth(name = "acme.audit", key(number))]
pub struct Audit {
    pub number: u32,
}

fn main() {}
