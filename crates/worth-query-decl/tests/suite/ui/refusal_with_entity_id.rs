use worth_query_decl::*;

type Handle = EntityId;

#[derive(Clone, Debug, ProducerRefusal)]
#[worth(namespace = "bank.hold")]
pub enum Refusal {
    #[worth(say = "account unavailable")]
    Unavailable { evidence: Option<Handle> },
}

fn main() {}
