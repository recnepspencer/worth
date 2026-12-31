use worth_query_decl::{EntityRef, WorthGroup, WorthEntity};
use worth_query_decl::lowering::{WorthGroup, WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "bank.account")]
pub struct Account {
    pub number: i64,
}

#[derive(WorthEntity)]
#[worth(name = "bank.other")]
pub struct Other {
    pub number: i64,
}

#[derive(WorthEntity)]
#[worth(name = "bank.allocation", disclosed_with = Account)]
pub struct Allocation {
    pub account: EntityRef<Account>,
    #[worth(weak_ref = "original allocation provenance")] pub other: EntityRef<Other>,
    pub pocket: Option<i64>,
    pub amount: u64,
}

#[derive(WorthGroup)]
#[worth(name="bank.pockets",groups(Allocation by (Allocation::POCKET)))]
pub struct Pockets;

#[derive(worth_query_decl::WorthReduction)]
#[worth(name="bank.amount",group=Pockets,leaf(Allocation::AMOUNT),summary=worth_query_decl::ExactSum<i64>)]
pub struct Total;

fn main() {}
