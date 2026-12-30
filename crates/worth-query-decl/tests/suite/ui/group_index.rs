use worth_query_decl::{EntityRef, WorthGroup, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "bank.account")]
pub struct Account {
    pub number: i64,
}

#[derive(WorthSchema)]
#[worth(entity = "bank.other")]
pub struct Other {
    pub number: i64,
}

#[derive(WorthSchema)]
#[worth(entity = "bank.allocation", disclosed_with = Account)]
pub struct Allocation {
    pub account: EntityRef<Account>,
    #[worth(weak_ref = "original allocation provenance")] pub other: EntityRef<Other>,
    pub pocket: Option<i64>,
    pub amount: u64,
}

#[derive(WorthGroup)]
#[worth(group="bank.pockets",groups(Allocation by (Allocation::POCKET)))]
pub struct Pockets;

#[derive(worth_query_decl::WorthReduction)]
#[worth(reduction="bank.amount",group=Pockets,leaf(Allocation::AMOUNT),summary=worth_query_decl::ExactSum<i64>)]
pub struct Total;

fn main() {}
