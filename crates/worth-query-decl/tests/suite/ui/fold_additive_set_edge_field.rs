use worth_query_decl::{ExactSum, WorthFold, WorthEntity};
use worth_query_decl::lowering::{FoldLaw, WorthFold, WorthEntity};
use std::collections::BTreeSet;

#[derive(WorthEntity)]
#[worth(name = "stock.item")]
pub struct Item {
    pub grams: i64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "stock.kit_line", from = Item, to = Item, acyclic, identifiable)]
pub struct Line {
    pub quantity: u64,
    #[worth(merge = "additive_set")]
    pub steps: BTreeSet<i64>,
}

#[derive(WorthFold)]
#[worth(name = "stock.kit_mass", along = Line, node(Item::GRAMS), edge(Line::QUANTITY, Line::STEPS), summary = ExactSum<u8>)]
pub struct Mass;
impl FoldLaw for Mass {
    fn node(item: MassNode) -> ExactSum<u8> {
        ExactSum::of(item.grams)
    }
}

fn main() {}
