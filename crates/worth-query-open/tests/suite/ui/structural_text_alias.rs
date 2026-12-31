use worth_query_decl::{BoundedString, WorthEntity};
type Text = BoundedString<64>;
#[derive(WorthEntity)]
#[worth(name = "stock.list", structural)]
pub struct List {
    pub title: Text,
}

fn main() {}
