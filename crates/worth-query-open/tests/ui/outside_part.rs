use worth::prelude::*;
#[entity(name = "bank.account")]
pub struct Account {
    pub amount: i64,
}
#[entity(name = "bank.ledger")]
pub struct Ledger {
    pub amount: i64,
}

#[part(entities(Ledger))]
impl Banking {
    #[action(name = "bank.adjust", writes(Account))]
    pub fn adjust(
        tx: &Tx<'_, Banking, Adjust>,
        id: EntityRef<Account>,
    ) -> Result<(), Error> {
        tx.set(id, Account::AMOUNT, 1)
    }
}
fn main() {}
