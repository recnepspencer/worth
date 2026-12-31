use worth_query_decl::*;
use worth_query_decl::lowering::*;

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "bank.evidence", opaque(layout = 1, max_bytes = 12))]
pub struct Evidence(pub Vec<u8>);

#[derive(Clone, Debug, ProducerRefusal)]
#[worth(name = "bank.hold")]
pub enum Refusal {
    #[worth(say = "account unavailable")]
    Unavailable { evidence: Option<BoundedString<12>> },
}

fn main() {}
