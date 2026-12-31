#[derive(worth_macros::WorthBinaryValue)]
#[worth(name = "acme.reading")]
pub struct Reading {
    pub celsius: f64,
}

fn main() {}
