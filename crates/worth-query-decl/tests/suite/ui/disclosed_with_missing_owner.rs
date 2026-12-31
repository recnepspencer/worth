use worth_query_decl::{EntityRef, WorthEntity};
use worth_query_decl::lowering::{WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "acme.account")]
pub struct Account {
    pub rate: i64,
}

/// The lawful twin: a sub-account names the account it is disclosed with.
#[derive(WorthEntity)]
#[worth(name = "acme.sub_account", disclosed_with = Account)]
pub struct SubAccount {
    pub parent: EntityRef<Account>,
    pub principal: i64,
}

/// No field names the owner, so no row could be placed with one.
#[derive(WorthEntity)]
#[worth(name = "acme.memo", disclosed_with = Account)]
pub struct Memo {
    pub principal: i64,
}

fn main() {}
