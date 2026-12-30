use worth_query_decl::*;

pub const PRIVATE: &str = "private information";

#[derive(Clone, Debug, ProducerRefusal)]
#[worth(namespace = "bank.hold")]
pub enum Refusal {
    #[worth(say = "unavailable {PRIVATE}")]
    Unavailable { code: u32 },
}

fn main() {}
