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

#[derive(WorthManagedIndex)]
#[worth(index = "bank.by_pocket", on = Allocation,
    group_sum(account, pocket, amount), unit = "bank.cent")]
pub struct ByPocket;

use worth_query_decl::{worth_program, BranchAuthorization, RebacPolicy};
use worth_query_host::PinnedSnapshot;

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
    let _ = pin.group_total::<Ordinary>(owner, 7);
    let _ = pin.group_total::<ByPocket>(owner, 7);
}

fn main() {}
