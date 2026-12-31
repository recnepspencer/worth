use worth_query_decl::{ExactSum, WorthFold, WorthEntity};
use worth_query_decl::lowering::{FoldLaw, WorthFold, WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "stock.item")]
pub struct Item { pub grams: i64 }

#[derive(WorthEntity)]
#[worth(name = "stock.box")]
pub struct Crate { pub grams: i64 }

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "stock.kit_line", from = Item, to = Crate, acyclic, identifiable)]
pub struct Line { pub quantity: u64 }

#[derive(WorthFold)]
#[worth(name = "stock.kit_mass", along = Line, node(Item::GRAMS), edge(Line::QUANTITY), summary = ExactSum<u8>)]
pub struct Mass;
impl FoldLaw for Mass {
    fn node(item: MassNode) -> ExactSum<u8> { ExactSum::of(item.grams) }
}

fn main() {}
