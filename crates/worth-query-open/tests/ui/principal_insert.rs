#[worth_query_decl::entity(name = "bank.entry", principal, edits(insert))]
pub struct Entry {
    pub account: u64,
    pub code: u64,
}
fn main() {}
