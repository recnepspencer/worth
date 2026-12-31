use worth_query_decl::*;
use worth_query_decl::lowering::*;

type Text = String;

#[derive(Clone, Debug, ProducerRefusal)]
#[worth(name = "bank.hold")]
pub enum Refusal {
    #[worth(say = "account unavailable")]
    Unavailable { evidence: Option<Text> },
}

fn main() {}
