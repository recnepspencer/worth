use worth_query_decl::*;

#[derive(Clone, Debug, ProducerRefusal)]
#[worth(namespace = "bank.hold")]
pub enum Refusal {
    #[worth(say = "unavailable {{code}} {code} ({code})")]
    Unavailable { code: u32 },
}

fn main() {
    assert_eq!(Refusal::Unavailable { code: 9 }.to_string(), "unavailable {code} 9 (9)");
}
