use worth_query_decl::{WorthProducer, WorthSchema};


#[derive(WorthSchema)]
#[worth(entity = "bank.account")]
pub struct Account {
    pub total: i64,
}

#[derive(WorthProducer)]
#[worth(producer = "bank.hold", subject = Account, output = i64, refusal = String)]
pub struct Hold;

fn main() {}
