use worth_query_decl::*;
use worth_query_decl::lowering::*;

#[derive(Clone, Debug, ProducerRefusal)]
pub enum Refusal {
    #[worth(say = "account unavailable")]
    Unavailable { evidence: u64 },
}

fn main() {}
