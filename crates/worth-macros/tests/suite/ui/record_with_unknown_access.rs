#[derive(worth_macros::WorthRecord)]
#[worth(name = "acme.open", key(code), access = "private")]
pub struct Open {
    pub code: u64,
}

fn main() {}
