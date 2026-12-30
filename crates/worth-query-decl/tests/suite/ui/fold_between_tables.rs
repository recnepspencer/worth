use worth_query_decl::{ExactSum, FoldLaw, WorthFold, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "stock.item")]
pub struct Item { pub grams: i64 }

#[derive(WorthSchema)]
#[worth(entity = "stock.box")]
pub struct Crate { pub grams: i64 }

#[derive(WorthSchema)]
#[worth(relation = "stock.kit_line", from = Item, to = Crate, acyclic, identifiable)]
pub struct Line { pub quantity: u64 }

#[derive(WorthFold)]
#[worth(fold = "stock.kit_mass", along = Line, node(Item::GRAMS), edge(Line::QUANTITY), summary = ExactSum<u8>)]
pub struct Mass;
impl FoldLaw for Mass {
    fn node(item: MassNode) -> ExactSum<u8> { ExactSum::of(item.grams) }
}

fn main() {}
