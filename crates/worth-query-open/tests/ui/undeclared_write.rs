#[worth_query_decl::entity(name = "bank.account")]
pub struct Account {
    pub amount: i64,
    pub floor: i64,
}

#[worth_query_decl::part(entities(Account))]
impl Banking {
    #[action(name = "bank.adjust", writes(Account::AMOUNT))]
    pub fn adjust(
        tx: &worth_query_host::Tx<'_, Banking, Adjust>,
        id: worth_query_decl::EntityRef<Account>,
    ) -> Result<(), worth_query_host::Error> {
        tx.set(id, Account::FLOOR, 1)
    }
}
fn main() {}
