use worth::prelude::*;
#[entity(name = "bank.account")]
pub struct Account {
    pub amount: i64,
    #[worth(initial = actor)]
    pub owner: Principal,
}
fn main() {
    let _ = Account::AMOUNT;
}
