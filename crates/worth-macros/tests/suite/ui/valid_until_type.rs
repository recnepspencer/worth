#[derive(worth_macros::WorthEntity)]
#[worth(name = "acme.quote")]
struct Quote {
    #[worth(valid_until)]
    end: i64,
}
fn main() {}
