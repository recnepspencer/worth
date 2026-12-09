#[derive(worth_macros::WorthSchema)]
#[worth(version = 2)]
pub struct Order {
    pub quantity: u32,
}

fn main() {}
