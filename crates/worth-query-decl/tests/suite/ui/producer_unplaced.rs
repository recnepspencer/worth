use worth_query_decl::{WorthSchema, WorthProducer, SecretField};

#[derive(WorthSchema)]
#[worth(entity = "ledger.account")]
pub struct Account {
    credit: u64,
    pin: SecretField<u64>,
}

impl Account {
    const ERASED: worth_query_decl::FieldRef<Self, u64> = Self::CREDIT.unplaced();
}

#[derive(WorthProducer)]
#[worth(producer = "ledger.balance", subject = Account, reads(Account::ERASED))]
pub struct Balance;

fn main() {}
