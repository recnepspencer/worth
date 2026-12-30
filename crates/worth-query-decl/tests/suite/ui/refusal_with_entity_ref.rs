use worth_query_decl::*;

#[derive(WorthSchema)]
#[worth(entity = "bank.account")]
pub struct Account { pub total: i64 }

#[derive(Clone, Debug, ProducerRefusal)]
#[worth(namespace = "bank.hold")]
pub enum Refusal {
    #[worth(say = "account unavailable")]
    Unavailable { evidence: EntityRef<Account> },
}

fn main() {}
