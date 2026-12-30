#[derive(worth_macros::WorthRecord)]
#[worth(record = "acme.quote", key(id), expiring)]
struct Quote {
    id: u64,
    #[worth(valid_until)]
    end: Timestamp,
}
fn main() {}
