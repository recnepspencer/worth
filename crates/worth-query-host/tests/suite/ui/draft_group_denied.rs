mod draft_group_read;
use draft_group_read::*;
use worth_query_decl::{worth_program, BranchAuthorization, EntityRef, RebacPolicy};
use worth_query_host::Draft;

worth_program! {
    pub struct Other;
    name: "other",
    entities: [Account, Customer, Allocation],
    actions: [Inspect],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn denied(
    draft: &mut Draft<'_, Bank, Inspect>,
    foreign: &mut Draft<'_, Other, Inspect>,
    account: EntityRef<Account>,
    customer: EntityRef<Customer>,
    hold: Allocation,
) {
    let _ = draft.reduced::<ByCreditLimit>(&Pockets::of(account,(7,)));
    let _ = foreign.reduced::<ByPocket>(&Pockets::of(account,(7,)));
    let _ = draft.reduced::<ByPocket>(&Pockets::of(customer,(7,)));
    let _ = draft.insert(hold);
}

fn main() {}
