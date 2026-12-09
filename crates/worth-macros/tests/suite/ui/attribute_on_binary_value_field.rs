#[derive(worth_macros::WorthBinaryValue)]
#[worth(namespace = "acme.point")]
pub struct Point {
    #[worth(sensitive)]
    pub x: u32,
}

fn main() {}
