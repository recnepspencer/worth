use worth_query_decl::{BoundedString, WorthEntity};
use worth_query_decl::lowering::{RowSelection, WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "fence.account")]
pub struct Account {
    pub label: BoundedString<8>,
    pub limit: i64,
}

#[worth_query_decl::view(of = Account)]
pub struct Labelled {
    pub label: BoundedString<8>,
}

#[worth_query_decl::view(of = Account)]
pub struct Limited {
    pub limit: u32,
}

fn main() {}
