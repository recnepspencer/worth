#[derive(worth_macros::WorthAction)]
#[worth(name = "acme.place", reads(Order), writes(Order))]
pub struct Place {
    pub quantity: u32,
}

fn main() {}
