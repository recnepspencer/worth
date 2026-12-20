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
    pub pocket: Option<i64>,
    pub amount: u64,
}

#[derive(WorthManagedIndex)]
#[worth(index = "bank.by_pocket", on = Allocation,
    group_sum(account, pocket, amount), unit = "bank.cent")]
pub struct ByPocket;

#[derive(WorthManagedIndex)]
#[worth(index = "bank.wrong_reference", on = Allocation,
    group_sum(other, pocket, amount), unit = "bank.cent")]
pub struct WrongReference;

#[derive(WorthManagedIndex)]
#[worth(index = "bank.not_a_reference", on = Allocation,
    group_sum(amount, pocket, amount), unit = "bank.cent")]
pub struct NotAReference;

fn main() {}
