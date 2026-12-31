#[derive(worth_macros::WorthBinaryValue)]
#[worth(name = "acme.words", opaque(layout = 1, max_bytes = 64))]
pub struct Words(pub Vec<u16>);

#[derive(worth_macros::WorthBinaryValue)]
#[worth(name = "acme.named", opaque(layout = 1, max_bytes = 64))]
pub struct Named {
    pub bytes: Vec<u8>,
}

#[derive(worth_macros::WorthBinaryValue)]
#[worth(name = "acme.tagged", opaque(layout = 1, max_bytes = 64))]
pub struct Tagged(pub Vec<u8>, pub u8);

#[derive(worth_macros::WorthBinaryValue)]
#[worth(name = "acme.unbounded", opaque(layout = 1))]
pub struct Unbounded(pub Vec<u8>);

fn main() {}
