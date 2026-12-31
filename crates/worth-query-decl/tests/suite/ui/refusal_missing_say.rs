use worth_query_decl::*;

#[derive(Clone, Debug, ProducerRefusal)]
#[worth(name = "bank.hold")]
pub enum Refusal {
    Unavailable { evidence: u64 },
}

fn main() {}
