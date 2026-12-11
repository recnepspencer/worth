use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthSchema,
};
use worth_query_host::{Draft, Error};

#[derive(WorthSchema)]
#[worth(entity = "fence.account")]
pub struct Account {
    pub limit: i64,
    pub floor: i64,
    #[worth(derived = "limit * 2")]
    pub headroom: i64,
}

#[derive(WorthAction)]
#[worth(action = "fence.teller", writes(Account))]
pub struct Teller {}

worth_program! {
    pub struct Bank;
    name: "fence.bank",
    entities: [Account],
    actions: [Teller],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// The lawful twin: the field the derivation reads is written.
fn raise(draft: &mut Draft<'_, Bank, Teller>, id: EntityRef<Account>) -> Result<(), Error> {
    draft.set(id, Account::LIMIT, 10)
}

/// The commit computes the derived field; no write sets it.
fn force(draft: &mut Draft<'_, Bank, Teller>, id: EntityRef<Account>) -> Result<(), Error> {
    draft.set(id, Account::HEADROOM, 20)
}

fn main() {}
