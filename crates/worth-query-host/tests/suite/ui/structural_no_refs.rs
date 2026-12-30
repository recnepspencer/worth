use worth_query_decl::{InlineBytes, WorthSchema};
#[derive(WorthSchema)]
#[worth(entity = "stock.list", structural)]
pub struct List {
    #[worth(no_refs)]
    pub code: InlineBytes<32>,
}

fn main() {}
