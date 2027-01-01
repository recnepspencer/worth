#[worth_query_decl::entity(name = "bank.account")]
pub struct Account {
    pub amount: i64,
    #[worth(written_by(Seal))]
    pub status: i64,
}

#[derive(worth_query_decl::WorthAction)]
#[worth(name = "bank.seal", writes(Account))]
pub struct Seal {}

#[worth_query_decl::part(entities(Account))]
impl Banking {
    #[action(name = "bank.adjust", writes(Account))]
    pub fn adjust(
        tx: &worth_query_host::Tx<'_, Banking, Adjust>,
        id: worth_query_decl::EntityRef<Account>,
    ) -> Result<(), worth_query_host::Error> {
        tx.set(id, Account::STATUS, 1)
    }
}
fn main() {}
