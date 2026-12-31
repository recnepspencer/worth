use worth_query_decl::WorthBinaryValue;

#[derive(WorthBinaryValue)]
#[worth(name = "acme.priority")]
pub enum Priority {
    Low,
    High,
}

fn main() {}
