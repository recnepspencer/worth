use worth_query_decl::{validate_summary, WorthBinaryValue, WorthSummary};

#[derive(Clone, Eq, PartialEq, WorthBinaryValue)]
#[worth(namespace = "stock.latest", version = 1)]
struct Latest(Option<u64>);

impl WorthSummary for Latest {
    const MAX_WIRE_BYTES: usize = 1024;
    fn empty() -> Self {
        Self(None)
    }
    fn combine(&self, later: &Self) -> Self {
        Self(later.0.or(self.0))
    }
    fn samples() -> Vec<Self> {
        vec![Self(None), Self(Some(0)), Self(Some(u64::MAX))]
    }
}

use worth_query_decl::{WorthSchema, WorthGroup, WorthReduction, ReductionLeaf, EntityRef};
#[derive(WorthSchema)]
#[worth(entity="stock.bin")]
struct Bin { code: u64 }
#[derive(WorthSchema)]
#[worth(entity="stock.movement",disclosed_with=Bin)]
struct Movement {bin:EntityRef<Bin>,posted:u64,delta:u64}
#[derive(WorthGroup)]
#[worth(group="stock.by_bin",groups(Movement by (Movement::POSTED)))]
struct ByBin;
impl ReductionLeaf<u64> for Latest {
    fn leaf(value:u64)->Self{Self(Some(value))}
}
#[derive(WorthReduction)]
#[worth(reduction="stock.latest_movement",group=ByBin,ordered_by=Movement::POSTED,leaf(Movement::DELTA),summary=Latest)]
struct LastMovement;

fn main(){assert!(validate_summary::<Latest>().is_ok());}
