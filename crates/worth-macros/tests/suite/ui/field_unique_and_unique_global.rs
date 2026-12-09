#[derive(worth_macros::WorthSchema)]
#[worth(entity = "acme.account")]
pub struct Account {
    #[worth(index(unique, unique_global))]
    pub iban: u64,
}

fn main() {}
