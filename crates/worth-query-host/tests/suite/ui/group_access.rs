use worth_query_decl::{EntityRef, WorthManagedIndex, WorthSchema};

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
    pub pocket: i64,
    pub amount: i64,
}

#[derive(worth_query_decl::WorthGroup)]
#[worth(group="bank.by_pocket.group",groups(Allocation by (Allocation::POCKET)))]
pub struct Pockets;

#[derive(worth_query_decl::WorthReduction)]
#[worth(reduction="bank.by_pocket", group=Pockets,leaf(Allocation::AMOUNT),summary=worth_query_decl::ExactSum<i64>)]
pub struct ByPocket;

use worth_query_decl::{worth_program, BranchAuthorization, RebacPolicy};
use worth_query_host::{PinnedSnapshot, SnapshotRead};

#[derive(WorthManagedIndex)]
#[worth(index = "bank.ordinary", on = Allocation, ordered(pocket))]
pub struct Ordinary;

worth_program! {
    pub struct Bank;
    name: "bank",
    entities: [Account, Other, Allocation],
    indexes: [Ordinary],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn cannot_read(pin: &PinnedSnapshot<Bank>, owner: EntityRef<Account>) {
    let _ = pin.reduction::<Ordinary>(&worth_query_decl::GroupRef::<Pockets>::new(owner,(7,)));
    let _ = pin.reduction::<ByPocket>(&worth_query_decl::GroupRef::<Pockets>::new(owner,(7,)));
}

fn main() {}
