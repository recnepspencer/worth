#[derive(worth_macros::WorthSchema)]
#[worth(entity = "acme.door", one_of(lock::state = [Open, Shut]))]
pub struct Door {
    pub number: u32,
}

fn main() {}
