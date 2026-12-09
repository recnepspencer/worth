#[derive(worth_macros::WorthSchema)]
#[worth(entity = "acme.slot")]
pub struct Slot<T> {
    pub value: T,
}

fn main() {}
