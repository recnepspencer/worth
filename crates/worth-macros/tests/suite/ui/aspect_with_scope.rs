#[derive(worth_macros::WorthRecord)]
#[worth(record = "acme.open", aspect_of = Door, scope = home)]
pub struct Open {
    pub since: u32,
}

fn main() {}
