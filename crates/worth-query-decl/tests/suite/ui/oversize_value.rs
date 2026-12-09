use worth_query_decl::WorthBinaryValue;

#[derive(WorthBinaryValue)]
#[worth(namespace = "acme.huge")]
pub struct Huge {
    pub first: [[u8; 65535]; 65535],
    pub second: [[u8; 65535]; 65535],
}

fn main() {}
