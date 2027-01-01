#[worth_query_decl::settle_inputs(reads(Account::CREDIT))]
struct Invalid { state: u64 }
fn main() {}
