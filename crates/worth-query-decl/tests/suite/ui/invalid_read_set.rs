#[derive(worth_query_decl::WorthReads)]
#[worth(reads(Account::CREDIT))]
struct Invalid { state: u64 }
fn main() {}
