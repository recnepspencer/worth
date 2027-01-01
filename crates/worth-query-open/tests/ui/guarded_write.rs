use worth::prelude::*;
#[entity(name = "bank.account")]
pub struct Account {
    pub amount: i64,
    #[worth(written_by(Seal))]
    pub status: i64,
}

#[derive(WorthAction)]
#[worth(name = "bank.seal", writes(Account))]
pub struct Seal {}

#[part(entities(Account))]
impl Banking {
    #[action(name = "bank.adjust", writes(Account))]
    pub fn adjust(
        tx: &Tx<'_, Banking, Adjust>,
        id: EntityRef<Account>,
    ) -> Result<(), Error> {
        tx.set(id, Account::STATUS, 1)
    }
}
fn main() {}
