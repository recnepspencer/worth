use worth_query_decl::*;

#[derive(Clone, Debug, ProducerRefusal)]
pub enum Refusal {
    #[worth(say = "account unavailable")]
    Unavailable { evidence: u64 },
}

fn main() {}
