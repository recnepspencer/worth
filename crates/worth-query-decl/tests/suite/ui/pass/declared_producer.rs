use worth_query_decl::{WorthSchema, WorthProducer, SecretField};

#[derive(WorthSchema)]
#[worth(entity = "ledger.account")]
pub struct Account {
    credit: u64,
    pin: SecretField<u64>,
    rule: worth_query_decl::FormulaField<worth_query_decl::Decimal>,
}

#[derive(worth_query_decl::WorthReads)]
#[worth(reads(Account::{CREDIT}))]
pub struct Available;

#[derive(WorthProducer)]
#[worth(producer = "ledger.balance", subject = Account, includes(Available), evaluates(Account::RULE))]
pub struct Balance;

fn main() {
    assert!(Balance::PRODUCER.is_required());
    let _: <Balance as WorthProducer>::Output = ();
}
