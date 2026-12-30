#[derive(worth_macros::WorthSchema)]
#[worth(entity = "acme.quote")]
struct Quote {
    #[worth(valid_until)]
    end: i64,
}
fn main() {}
