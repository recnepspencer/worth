use worth_query_decl::{Label, WorthSchema};
#[derive(WorthSchema)]
#[worth(entity = "stock.list", structural)]
pub struct List { pub title: Label<32> }
#[derive(WorthSchema)]
#[worth(entity = "stock.item", structural)]
pub struct Item {
    #[worth(weak_ref = "history")]
    pub list: worth_query_decl::EntityRef<List>,
}

fn main() {}
