#[worth_query_decl::entity(name = "bank.account")]
pub struct Account {
    pub amount: i64,
    #[worth(initial = actor)]
    pub owner: worth_query_decl::Principal,
}
fn main() {
    let _ = Account::AMOUNT;
}
