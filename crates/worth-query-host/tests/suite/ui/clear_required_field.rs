use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, WorthAction,
    WorthSchema,
};
use worth_query_host::{Draft, Error};

#[derive(WorthSchema)]
#[worth(entity = "fence.account")]
pub struct Account {
    pub label: BoundedString<8>,
    pub note: Option<BoundedString<8>>,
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

/// The lawful twin: an optional field is cleared.
fn clear_note(draft: &mut Draft<'_, Bank, Teller>, id: EntityRef<Account>) -> Result<(), Error> {
    draft.clear(id, Account::NOTE)
}

fn clear_label(draft: &mut Draft<'_, Bank, Teller>, id: EntityRef<Account>) -> Result<(), Error> {
    draft.clear(id, Account::LABEL)
}

fn main() {}
