use worth_query_decl::{EntityRef, WorthIndex, WorthEntity};
use worth_query_decl::lowering::{WorthIndex, WorthEntity};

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
    pub pocket: i64,
    pub amount: i64,
}

#[derive(worth_query_decl::WorthGroup)]
#[worth(name="bank.by_pocket.group",groups(Allocation by (Allocation::POCKET)))]
pub struct Pockets;

#[derive(worth_query_decl::WorthReduction)]
#[worth(name="bank.by_pocket", group=Pockets,leaf(Allocation::AMOUNT),summary=worth_query_decl::ExactSum<i64>)]
pub struct ByPocket;

use worth_query_decl::{worth_program, BranchAuthorization, RebacPolicy};
use worth_query_host::{PinnedSnapshot, SnapshotRead};

#[derive(WorthIndex)]
#[worth(name = "bank.ordinary", on = Allocation, ordered(pocket))]
pub struct Ordinary;

worth_program! {
    pub struct Bank;
    name: "bank",


    
    declare: [Ordinary, Account, Other, Allocation],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn cannot_read(pin: &PinnedSnapshot<Bank>, owner: EntityRef<Account>) {
    let _ = pin.reduction::<Ordinary>(&worth_query_decl::lowering::GroupRef::<Pockets>::new(owner,(7,)));
    let _ = pin.reduction::<ByPocket>(&worth_query_decl::lowering::GroupRef::<Pockets>::new(owner,(7,)));
}

fn main() {}
