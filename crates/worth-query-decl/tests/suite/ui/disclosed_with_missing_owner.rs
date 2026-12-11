use worth_query_decl::{EntityRef, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "acme.account")]
pub struct Account {
    pub rate: i64,
}

/// The lawful twin: a sub-account names the account it is disclosed with.
#[derive(WorthSchema)]
#[worth(entity = "acme.sub_account", disclosed_with = Account)]
pub struct SubAccount {
    pub parent: EntityRef<Account>,
    pub principal: i64,
}

/// No field names the owner, so no row could be placed with one.
#[derive(WorthSchema)]
#[worth(entity = "acme.memo", disclosed_with = Account)]
pub struct Memo {
    pub principal: i64,
}

fn main() {}
