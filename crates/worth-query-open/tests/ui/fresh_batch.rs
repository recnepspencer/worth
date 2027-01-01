#[worth_query_decl::entity(name = "bank.account")]
pub struct Account {
    pub amount: i64,
}

#[worth_query_decl::part(entities(Account))]
impl Banking {
    #[action(name = "bank.adjust", writes(Account), fresh_auth(max_age_secs = 60))]
    pub fn adjust(
        tx: &worth_query_host::Tx<'_, Banking, Adjust>,
        id: worth_query_decl::EntityRef<Account>,
    ) -> Result<(), worth_query_host::Error> {
        tx.set(id, Account::AMOUNT, 1)
    }
}
pub fn submit(input: Adjust) {
    let _: worth_query_host::Batch<Banking> = worth_query_host::batch![input];
}
fn main() {}
