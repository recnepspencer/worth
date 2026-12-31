use worth_query_decl::{WorthEntity, WorthProducer, SecretField};
use worth_query_decl::lowering::{WorthEntity, WorthProducer};

#[derive(WorthEntity)]
#[worth(name = "ledger.account")]
pub struct Account {
    credit: u64,
    pin: SecretField<u64>,
}

#[derive(WorthProducer)]
#[worth(name = "ledger.balance", subject = Account, reads(Account::DEBIT), output = u64)]
pub struct Balance;

fn main() {}
