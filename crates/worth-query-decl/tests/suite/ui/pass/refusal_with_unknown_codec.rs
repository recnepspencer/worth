use worth_query_decl::*;

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(opaque(namespace = "bank.evidence", layout = 1, max_bytes = 12))]
pub struct Evidence(pub Vec<u8>);

#[derive(Clone, Debug, ProducerRefusal)]
#[worth(namespace = "bank.hold")]
pub enum Refusal {
    #[worth(say = "account unavailable")]
    Unavailable { evidence: Option<BoundedString<12>> },
}

fn main() {}
