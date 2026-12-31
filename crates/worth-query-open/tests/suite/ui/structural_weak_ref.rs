use worth_query_decl::{Label, WorthEntity};
use worth_query_decl::lowering::{WorthEntity};
#[derive(WorthEntity)]
#[worth(name = "stock.list", structural)]
pub struct List { pub title: Label<32> }
#[derive(WorthEntity)]
#[worth(name = "stock.item", structural)]
pub struct Item {
    #[worth(weak_ref = "history")]
    pub list: worth_query_decl::EntityRef<List>,
}

fn main() {}
