use worth_query_decl::{ProducerRefusal, WorthEntity};
use worth_query_decl::lowering::{ProducerRefusal, WorthEntity};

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

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "bank.hold", question = worth_query_decl::EntityRef<Account>, check(pass = i64, fail = HoldRefusal))]
pub struct Hold;

fn main() {}
