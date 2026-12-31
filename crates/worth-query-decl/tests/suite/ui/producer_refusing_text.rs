use worth_query_decl::{WorthProducer, WorthEntity};


#[derive(WorthEntity)]
#[worth(name = "bank.account")]
pub struct Account {
    pub total: i64,
}

#[derive(WorthProducer)]
#[worth(name = "bank.hold", subject = Account, output = i64, refusal = String)]
pub struct Hold;

fn main() {}
