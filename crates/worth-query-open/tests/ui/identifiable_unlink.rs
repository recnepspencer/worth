#[worth_query_decl::relation(
    name = "bank.transfer", from = Account, to = Account,
    identifiable, edits(unlink)
)]
pub struct Transfer {
    pub amount: i64,
}
fn main() {}
