use worth_query_decl::{InlineBytes, WorthEntity};
use worth_query_decl::lowering::{WorthEntity};
#[derive(WorthEntity)]
#[worth(name = "stock.list", structural)]
pub struct List {
    #[worth(no_refs)]
    pub code: InlineBytes<32>,
}

fn main() {}
