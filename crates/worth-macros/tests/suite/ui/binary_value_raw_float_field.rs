#[derive(worth_macros::WorthBinaryValue)]
#[worth(namespace = "acme.reading")]
pub struct Reading {
    pub celsius: f64,
}

fn main() {}
