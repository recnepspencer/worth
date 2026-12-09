#[derive(worth_macros::WorthSchema)]
#[worth(relation = "acme.authored", from = Paper, to = Person, deny_on())]
pub struct Authored {
    pub since: u64,
}

fn main() {}
