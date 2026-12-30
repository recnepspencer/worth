use worth_query_decl::*;

#[derive(Clone, Debug, ProducerRefusal)]
#[worth(namespace = "bank.hold")]
pub enum Refusal {
    #[worth(say = "account unavailable")]
    Unavailable { evidence: Option<BoundedString<16>> },
}

fn main() {}
