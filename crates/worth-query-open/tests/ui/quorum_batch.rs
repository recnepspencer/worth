#[worth_query_decl::entity(name = "bank.account")]
pub struct Account {
    pub amount: i64,
}
const ONE: worth_query_decl::QuorumExpr = worth_query_decl::QuorumExpr::AtLeast {
    count: std::num::NonZeroU8::MIN,
    ability: worth_query_decl::Ability::Approve,
    distinct_from_authors: true,
};

#[worth_query_decl::part(entities(Account))]
impl Banking {
    #[action(name="bank.adjust",writes(Account),branch_quorum = ONE)]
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
