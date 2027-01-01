use worth::prelude::*;
#[entity(name = "bank.account")]
pub struct Account {
    pub amount: i64,
    pub floor: i64,
}

#[part(entities(Account))]
impl Banking {
    #[action(name = "bank.adjust", writes(Account::AMOUNT))]
    pub fn adjust(
        tx: &Tx<'_, Banking, Adjust>,
        id: EntityRef<Account>,
    ) -> Result<(), Error> {
        tx.set(id, Account::FLOOR, 1)
    }
}
fn main() {}
