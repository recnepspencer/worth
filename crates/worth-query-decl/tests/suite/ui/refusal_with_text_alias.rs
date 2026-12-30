use worth_query_decl::*;

type Text = String;

#[derive(Clone, Debug, ProducerRefusal)]
#[worth(namespace = "bank.hold")]
pub enum Refusal {
    #[worth(say = "account unavailable")]
    Unavailable { evidence: Option<Text> },
}

fn main() {}
