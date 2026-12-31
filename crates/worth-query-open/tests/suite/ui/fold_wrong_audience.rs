//! A reader fold has no released answer, and a released fold has no
//! computation a reader may run.
use worth_query_decl::{worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthBinaryValue, WorthFold, WorthEntity, WorthSummary};
use worth_query_decl::lowering::{FoldLaw, WorthFold, WorthEntity};
use worth_query_host::PinnedSnapshot;
use worth_query_ops::PinnedSnapshotOpsExt;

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



    declare: [Item, Mass, Shipping, Line],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn read(pin: &PinnedSnapshot<Stock>, item: EntityRef<Item>) {
    let _ = pin.fold::<Mass>(item);
    let _ = pin.released_fold::<Shipping>(item);
    let _ = pin.released_fold::<Mass>(item);
    let _ = pin.fold::<Shipping>(item);
}

fn main() {}
