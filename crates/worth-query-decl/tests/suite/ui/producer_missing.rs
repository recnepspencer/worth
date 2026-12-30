use worth_query_decl::{WorthSchema, WorthProducer, SecretField};

#[derive(WorthSchema)]
#[worth(entity = "ledger.account")]
pub struct Account {
    credit: u64,
    pin: SecretField<u64>,
}

#[derive(WorthProducer)]
#[worth(producer = "ledger.balance", subject = Account, reads(Account::DEBIT))]
pub struct Balance;

fn main() {}
