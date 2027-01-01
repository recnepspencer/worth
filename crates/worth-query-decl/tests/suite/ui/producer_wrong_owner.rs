use worth_query_decl::{WorthEntity, WorthProducer, SecretField};
use worth_query_decl::lowering::{WorthEntity, WorthProducer};

#[derive(WorthEntity)]
#[worth(name = "ledger.account")]
pub struct Account {
    credit: u64,
    pin: SecretField<u64>,
}

#[derive(WorthEntity)]
#[worth(name = "ledger.other")]
pub struct Other { amount: u64 }

impl Account {
    const OTHER: worth_query_decl::lowering::FieldRef<Other, u64, <Other as worth_query_decl::lowering::GroupField<0>>::Marker> = Other::AMOUNT;
}

#[derive(WorthProducer)]
#[worth(name = "ledger.balance", subject = Account, reads(Account::OTHER), output = u64)]
pub struct Balance;

fn main() {}
