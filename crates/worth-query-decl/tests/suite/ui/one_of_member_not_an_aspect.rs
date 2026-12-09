use worth_query_decl::{WorthRecord, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "acme.door", one_of(state = [Open, Audit]))]
pub struct Door {
    pub number: u32,
}

#[derive(WorthRecord)]
#[worth(record = "acme.open", aspect_of = Door)]
pub struct Open {
    pub since: u32,
}

#[derive(WorthRecord)]
#[worth(record = "acme.audit", key(number))]
pub struct Audit {
    pub number: u32,
}

fn main() {}
