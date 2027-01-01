use worth::prelude::*;
#[entity(name = "bank.account")]
pub struct Account {
    pub amount: i64,
    #[worth(derived = "amount * 2")]
    pub total: i64,
}

#[part(entities(Account))]
impl Banking {
    #[action(name = "bank.adjust", writes(Account))]
    pub fn adjust(
        tx: &Tx<'_, Banking, Adjust>,
        id: EntityRef<Account>,
    ) -> Result<(), Error> {
        tx.set(id, Account::TOTAL, 1)
    }
}
fn main() {}
