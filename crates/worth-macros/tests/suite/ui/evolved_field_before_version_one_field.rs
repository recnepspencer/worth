#[derive(worth_macros::WorthBinaryValue)]
#[worth(namespace = "acme.reading", version = 2)]
pub struct Reading {
    #[worth(since = 2)]
    pub humidity: u8,
    pub celsius: i32,
}

fn main() {}
