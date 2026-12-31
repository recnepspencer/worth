#[derive(worth_macros::WorthEntity)]
#[worth(name = "acme.account")]
pub struct Account {
    #[worth(index(unique, unique_global))]
    pub iban: u64,
}

fn main() {}
