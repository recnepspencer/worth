#[derive(worth_macros::WorthRecord)]
#[worth(name = "acme.open", aspect_of = Door, scope = home)]
pub struct Open {
    pub since: u32,
}

fn main() {}
