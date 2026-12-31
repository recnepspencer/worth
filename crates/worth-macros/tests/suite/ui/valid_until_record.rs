#[derive(worth_macros::WorthRecord)]
#[worth(name = "acme.quote", key(id), expiring)]
struct Quote {
    id: u64,
    #[worth(valid_until)]
    end: Timestamp,
}
fn main() {}
