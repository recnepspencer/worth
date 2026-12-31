#[derive(worth_macros::WorthRelation)]
#[worth(name = "acme.authored", from = Paper, to = Person, deny_on())]
pub struct Authored {
    pub since: u64,
}

fn main() {}
