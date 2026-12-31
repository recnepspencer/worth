#[derive(worth_macros::WorthBinaryValue)]
#[worth(name = "acme.reading", version = 3)]
pub struct Reading {
    pub celsius: i32,
    #[worth(since = 3)]
    pub sensor: u16,
    #[worth(since = 2)]
    pub humidity: u8,
}

fn main() {}
