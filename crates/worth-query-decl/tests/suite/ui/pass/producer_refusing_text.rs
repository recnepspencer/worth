use worth_query_decl::{ProducerRefusal, WorthProducer, WorthEntity};
use worth_query_decl::lowering::{ProducerRefusal, WorthProducer, WorthEntity};

#[derive(Clone, Debug, ProducerRefusal)]
#[worth(name = "bank.hold_refusal")]
pub enum HoldRefusal {
    #[worth(say = "the account is missing")]
    AccountMissing,
}

#[derive(WorthEntity)]
#[worth(name = "bank.account")]
pub struct Account {
    pub total: i64,
}

#[derive(WorthProducer)]
#[worth(name = "bank.hold", subject = Account, output = i64, refusal = HoldRefusal)]
pub struct Hold;

fn main() {}
