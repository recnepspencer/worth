use worth_query_decl::*;

#[derive(Clone, Debug, ProducerRefusal)]
#[worth(namespace = "bank.hold")]
pub enum Refusal {
    Unavailable { evidence: u64 },
}

fn main() {}
