use worth::prelude::*;
#[entity(name = "bank.account", placd_in = "public")]
pub struct Account {
    pub amount: i64,
}
fn main() {
    let _ = Account::AMOUNT;
}
