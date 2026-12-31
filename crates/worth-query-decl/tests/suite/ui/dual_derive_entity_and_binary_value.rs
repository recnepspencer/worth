use worth_query_decl::{WorthBinaryValue, WorthEntity};

#[derive(WorthEntity, WorthBinaryValue)]
#[worth(name = "acme.dual")]
pub struct DualRole {
    pub id: u64,
}

fn main() {}
