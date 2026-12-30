use worth_query_decl::{WorthSchema, WorthProducer, SecretField};

#[derive(WorthSchema)]
#[worth(entity = "ledger.account")]
pub struct Account {
    credit: u64,
    pin: SecretField<u64>,
}

#[derive(WorthSchema)]
#[worth(entity = "ledger.other")]
pub struct Other { amount: u64 }

impl Account {
    const OTHER: worth_query_decl::FieldRef<Other, u64, 0> = Other::AMOUNT;
}

#[derive(WorthProducer)]
#[worth(producer = "ledger.balance", subject = Account, reads(Account::OTHER))]
pub struct Balance;

fn main() {}
