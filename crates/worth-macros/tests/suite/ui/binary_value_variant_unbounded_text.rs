#[derive(worth_macros::WorthBinaryValue)]
#[worth(namespace = "acme.label")]
#[repr(u8)]
pub enum Label {
    Plain(String) = 1,
}

fn main() {}
