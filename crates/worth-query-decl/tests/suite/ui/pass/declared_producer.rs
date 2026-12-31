use worth_query_decl::{WorthEntity, WorthProducer, SecretField};
use worth_query_decl::lowering::{WorthEntity, WorthProducer};

#[derive(WorthEntity)]
#[worth(name = "ledger.account")]
pub struct Account {
    credit: u64,
    pin: SecretField<u64>,
    rule: worth_query_decl::lowering::FormulaField<worth_query_decl::Decimal>,
}

#[derive(worth_query_decl::WorthReads)]
#[worth(reads(Account::{CREDIT}))]
pub struct Available;

#[derive(WorthProducer)]
#[worth(name = "ledger.balance", subject = Account, includes(Available), evaluates(Account::RULE), output = u64)]
pub struct Balance;

fn main() {
    assert!(Balance::PRODUCER.is_required());
    let _: <Balance as WorthProducer>::Output = 0;
}
