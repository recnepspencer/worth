use worth_query_decl::lowering::ReductionLeaf;
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, ProgramDecl, RebacPolicy, WorthBinaryValue,
    WorthEntity, WorthGroup, WorthReduction, WorthSummary,
};

#[derive(Clone, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "stock.latest", version = 1)]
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

#[derive(WorthEntity)]
#[worth(name = "stock.bin")]
struct Bin {
    code: u64,
}

#[derive(WorthEntity)]
#[worth(name = "stock.movement", disclosed_with = Bin)]
struct Movement {
    bin: EntityRef<Bin>,
    posted: u64,
    delta: u64,
}

#[derive(WorthGroup)]
#[worth(name = "stock.by_bin", groups(Movement by (Movement::POSTED)))]
struct ByBin;

impl ReductionLeaf<u64> for Latest {
    fn leaf(value: u64) -> Self {
        Self(Some(value))
    }
}

#[derive(WorthReduction)]
#[worth(
    name = "stock.latest_movement",
    group = ByBin,
    ordered_by = Movement::POSTED,
    leaf(Movement::DELTA),
    summary = Latest
)]
struct LastMovement;

worth_program! {
    struct Stock;
    name: "stock",
    declare: [Bin, Movement, LastMovement],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn main() {
    assert!(ProgramDecl::of::<Stock>().is_ok());
}
