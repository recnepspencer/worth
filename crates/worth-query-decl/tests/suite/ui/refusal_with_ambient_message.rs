use worth_query_decl::*;
use worth_query_decl::lowering::*;

pub const PRIVATE: &str = "private information";

#[derive(Clone, Debug, ProducerRefusal)]
#[worth(name = "bank.hold")]
pub enum Refusal {
    #[worth(say = "unavailable {PRIVATE}")]
    Unavailable { code: u32 },
}

fn main() {}
