use worth::prelude::*;
#[entity(name = "bank.account")]
pub struct Account {
    pub amount: i64,
}

#[part(entities(Account))]
impl Banking {
    #[action(name = "bank.adjust", writes(Account), fresh_auth(max_age_secs = 60))]
    pub fn adjust(
        tx: &Tx<'_, Banking, Adjust>,
        id: EntityRef<Account>,
    ) -> Result<(), Error> {
        tx.set(id, Account::AMOUNT, 1)
    }
}
pub fn submit(input: Adjust) {
    let _: Batch<Banking> = batch![input];
}
fn main() {}
