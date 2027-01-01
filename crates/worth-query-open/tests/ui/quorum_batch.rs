use worth::prelude::*;
#[entity(name = "bank.account")]
pub struct Account {
    pub amount: i64,
}
const ONE: QuorumExpr = QuorumExpr::AtLeast {
    count: std::num::NonZeroU8::MIN,
    ability: Ability::Approve,
    distinct_from_authors: true,
};

#[part(entities(Account))]
impl Banking {
    #[action(name="bank.adjust",writes(Account),branch_quorum = ONE)]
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
