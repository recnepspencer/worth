use worth_query_decl::*;
use worth_query_decl::lowering::*;

#[derive(Clone, Debug, ProducerRefusal)]
#[worth(name = "bank.hold")]
pub enum Refusal {
    #[worth(say = "account unavailable")]
    Unavailable { evidence: BoundedString<32> },
}

fn main() {}
