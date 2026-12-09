use worth_query_decl::WorthBinaryValue;

#[derive(WorthBinaryValue)]
#[worth(namespace = "acme.priority")]
#[repr(u8)]
pub enum Priority {
    Low = 1,
    High,
}

fn main() {}
