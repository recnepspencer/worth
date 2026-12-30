use worth_query_decl::{WorthProducer, WorthSchema};


#[derive(WorthSchema)]
#[worth(entity = "bank.account")]
pub struct Account {
    pub total: i64,
}

#[derive(WorthProducer)]
#[worth(producer = "bank.hold", subject = Account, check(pass = i64, fail = bool))]
pub struct Hold;

fn main() {}
