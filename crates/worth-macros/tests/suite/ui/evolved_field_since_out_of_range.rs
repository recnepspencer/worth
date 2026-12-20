#[derive(worth_macros::WorthBinaryValue)]
#[worth(namespace = "acme.reading", version = 2)]
pub struct AtVersionOne {
    pub celsius: i32,
    #[worth(since = 1)]
    pub humidity: u8,
}

#[derive(worth_macros::WorthBinaryValue)]
#[worth(namespace = "acme.reading", version = 2)]
pub struct PastTheVersion {
    pub celsius: i32,
    #[worth(since = 3)]
    pub humidity: u8,
}

#[derive(worth_macros::WorthBinaryValue)]
#[worth(namespace = "acme.reading", version = 2)]
pub struct DefaultWithoutSince {
    #[worth(default = "zero")]
    pub celsius: i32,
}

fn main() {}
