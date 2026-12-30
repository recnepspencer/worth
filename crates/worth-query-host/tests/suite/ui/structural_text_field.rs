use worth_query_decl::{Label, WorthSchema};
#[derive(WorthSchema)]
#[worth(entity = "stock.list", structural)]
pub struct List { pub title: Label<32> }

mod lines {
    use super::List;
    use worth_query_decl::{BoundedString, EntityRef, WorthSchema};
    #[derive(WorthSchema)]
    #[worth(entity = "stock.line", disclosed_with = List)]
    pub struct Line {
        pub list: EntityRef<List>,
        pub bin_code: BoundedString<32>,
    }
}

fn main() {}
