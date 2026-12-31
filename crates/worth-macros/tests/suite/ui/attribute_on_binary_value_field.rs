#[derive(worth_macros::WorthBinaryValue)]
#[worth(name = "acme.point")]
pub struct Point {
    #[worth(sensitive)]
    pub x: u32,
}

fn main() {}
