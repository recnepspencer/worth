use worth_query_decl::*;
use worth_query_decl::lowering::*;

#[derive(Clone, Debug, ProducerRefusal)]
#[worth(name = "bank.hold")]
pub enum Refusal {
    #[worth(say = "unavailable {{code}} {code} ({code})")]
    Unavailable { code: u32 },
}

fn main() {
    assert_eq!(Refusal::Unavailable { code: 9 }.to_string(), "unavailable {code} 9 (9)");
}
