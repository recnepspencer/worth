use worth_query_decl::{BoundedString, WorthSchema};
type Text = BoundedString<64>;
#[derive(WorthSchema)]
#[worth(entity = "stock.list", structural)]
pub struct List {
    pub title: Text,
}

fn main() {}
