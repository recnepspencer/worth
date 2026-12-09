#[derive(worth_macros::WorthAction)]
#[worth(action = "acme.place")]
pub struct Place {
    pub quantity: u32,
}

fn main() {}
