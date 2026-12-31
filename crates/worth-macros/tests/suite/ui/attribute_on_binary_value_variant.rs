#[derive(worth_macros::WorthBinaryValue)]
#[worth(name = "acme.priority")]
#[repr(u8)]
pub enum Priority {
    Low = 1,
    #[worth(tag = 3)]
    High = 2,
}

fn main() {}
