use worth_query_decl::{worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthIndex, WorthEntity};
use worth_query_decl::lowering::{WorthIndex, WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "bank.account")]
pub struct Account { pub number: i64 }

#[derive(WorthEntity)]
#[worth(name = "bank.allocation", disclosed_with = Account)]
pub struct Allocation {
    pub account: EntityRef<Account>,
    pub pocket: i64,
    pub amount: i64,
}

#[derive(worth_query_decl::WorthGroup)]
#[worth(name="bank.by_pocket.group",groups(Allocation by (Allocation::POCKET)))]
pub struct Pockets;

#[derive(worth_query_decl::WorthReduction)]
#[worth(name="bank.by_pocket", group=Pockets,leaf(Allocation::AMOUNT),summary=worth_query_decl::ExactSum<i64>)]
pub struct ByPocket;

#[derive(WorthIndex)]
#[worth(name = "bank.ordered", on = Allocation, ordered(pocket))]
pub struct Ordered;

worth_program! {
    pub struct Bank;
    name: "bank",



    
    declare: [nonnegative(Ordered, "bank.ordered_floor"), nonnegative(ByPocket, "bank.missing"), Ordered, Account, Allocation],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn main() {}

#[derive(worth_query_decl::WorthGroup)]
#[worth(name="bank.pairs",groups(Allocation by (Allocation::POCKET, Allocation::AMOUNT)))]
pub struct Pairs;

#[derive(worth_query_decl::WorthReduction)]
#[worth(name="bank.by_pair",group=Pairs,leaf(Allocation::AMOUNT),summary=worth_query_decl::ExactSum<i64>)]
pub struct ByPair;

const _: worth_query_decl::lowering::RuleDecl = worth_query_decl::lowering::RuleDecl::nonnegative::<ByPair>("bank.pair_floor");
