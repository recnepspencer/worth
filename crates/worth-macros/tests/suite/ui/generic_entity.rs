#[derive(worth_macros::WorthEntity)]
#[worth(name = "acme.slot")]
pub struct Slot<T> {
    pub value: T,
}

fn main() {}
