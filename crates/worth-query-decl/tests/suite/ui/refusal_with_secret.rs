use worth_query_decl::{ProducerRefusal, lowering::SecretEnvelope};
use worth_query_decl::lowering::{ProducerRefusal};

#[derive(Clone, Debug, ProducerRefusal)]
#[worth(name = "bank.hold")]
pub enum Refusal {
    #[worth(say = "account unavailable")]
    Unavailable { evidence: Option<SecretEnvelope> },
}

fn main() {}
