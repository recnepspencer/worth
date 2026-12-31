//! A reader fold has no released answer, and a released fold has no
//! computation a reader may run.
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, FoldLaw, RebacPolicy, WorthBinaryValue,
    WorthFold, WorthEntity, WorthSummary,
};
use worth_query_host::{PinnedSnapshot, Work};

#[derive(WorthEntity)]
#[worth(name = "stock.item")]
pub struct Item {
    pub grams: u64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "stock.kit_line", from = Item, to = Item, acyclic, identifiable)]
pub struct Line {
    pub quantity: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "stock.grams")]
pub struct Grams(u64);
impl WorthSummary for Grams {
    const MAX_WIRE_BYTES: usize = 8;
    fn empty() -> Self {
        Self(0)
    }
    fn combine(&self, later: &Self) -> Self {
        Self(self.0.saturating_add(later.0))
    }
    fn samples() -> Vec<Self> {
        vec![Self(0), Self(1)]
    }
}

#[derive(WorthFold)]
#[worth(name = "stock.mass", along = Line, node(Item::GRAMS), summary = Grams)]
pub struct Mass;
impl FoldLaw for Mass {
    fn node(item: MassNode) -> Grams {
        Grams(item.grams)
    }
}

#[derive(WorthFold)]
#[worth(name = "stock.shipping", along = Line, node(Item::GRAMS), summary = Grams, releases = "carriers need the mass")]
pub struct Shipping;
impl FoldLaw for Shipping {
    fn node(item: ShippingNode) -> Grams {
        Grams(item.grams)
    }
}

worth_program! {
    pub struct Stock;
    name: "stock.world",
    entities: [Item],
    relations: [Line],
    folds: [Mass, Shipping],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn read(pin: &PinnedSnapshot<Stock>, work: &Work, item: EntityRef<Item>) {
    let _ = pin.folded::<Mass>(work, item);
    let _ = pin.released::<Shipping>(item);
    let _ = pin.released::<Mass>(item);
    let _ = pin.folded::<Shipping>(work, item);
}

fn main() {}
