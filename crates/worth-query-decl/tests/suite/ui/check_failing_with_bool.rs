use worth_query_decl::{WorthProducer, WorthEntity};
use worth_query_decl::lowering::{WorthProducer, WorthEntity};


#[derive(WorthEntity)]
#[worth(name = "bank.account")]
pub struct Account {
    pub total: i64,
}

#[derive(WorthProducer)]
#[worth(name = "bank.hold", subject = Account, check(pass = i64, fail = bool))]
pub struct Hold;

fn main() {}
