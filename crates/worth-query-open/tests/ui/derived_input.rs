use worth::prelude::*;
#[entity(name = "bank.account")]
pub struct Account {
    pub amount: i64,
    #[worth(derived = "amount * 2")]
    pub total: i64,
}
fn main() {
    let _ = NewAccount {
        amount: 1,
        total: 2,
    };
}
