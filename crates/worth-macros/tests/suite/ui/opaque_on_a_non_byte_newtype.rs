#[derive(worth_macros::WorthBinaryValue)]
#[worth(opaque(namespace = "acme.words", layout = 1, max_bytes = 64))]
pub struct Words(pub Vec<u16>);

#[derive(worth_macros::WorthBinaryValue)]
#[worth(opaque(namespace = "acme.named", layout = 1, max_bytes = 64))]
pub struct Named {
    pub bytes: Vec<u8>,
}

#[derive(worth_macros::WorthBinaryValue)]
#[worth(opaque(namespace = "acme.tagged", layout = 1, max_bytes = 64))]
pub struct Tagged(pub Vec<u8>, pub u8);

#[derive(worth_macros::WorthBinaryValue)]
#[worth(opaque(namespace = "acme.unbounded", layout = 1))]
pub struct Unbounded(pub Vec<u8>);

fn main() {}
