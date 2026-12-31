#[derive(worth_macros::WorthEntity)]
#[worth(name = "acme.door", one_of(lock::state = [Open, Shut]))]
pub struct Door {
    pub number: u32,
}

fn main() {}
