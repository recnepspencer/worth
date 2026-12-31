use worth_query_decl::{worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthEntity};
use worth_query_decl::lowering::{WorthAction, WorthEntity};
use worth_query_host::{Draft, Error};

#[derive(WorthEntity)]
#[worth(name = "fence.account")]
pub struct Account {
    pub label: BoundedString<8>,
    pub note: Option<BoundedString<8>>,
}

#[derive(WorthAction)]
#[worth(name = "fence.teller", writes(Account))]
pub struct Teller {}

worth_program! {
    pub struct Bank;
    name: "fence.bank",


    declare: [Account, Teller],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// The lawful twin: an optional field is cleared.
fn clear_note(draft: &mut Draft<'_, Bank, Teller>, id: EntityRef<Account>) -> Result<(), Error> {
    draft.set(id, Account::NOTE, None)
}

fn clear_label(draft: &mut Draft<'_, Bank, Teller>, id: EntityRef<Account>) -> Result<(), Error> {
    draft.set(id, Account::LABEL, None)
}

fn main() {}
