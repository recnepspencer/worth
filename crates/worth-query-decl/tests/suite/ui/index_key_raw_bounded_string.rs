use worth_query_decl::{BoundedString, WorthEntity, WorthIndex};

#[derive(WorthEntity)]
#[worth(name = "acme.item")]
pub struct Item {
    pub code: BoundedString<32>,
}

#[derive(WorthIndex)]
#[worth(name = "acme.item_by_code", on = Item, ordered(code))]
pub struct ItemByCode;

fn main() {}
