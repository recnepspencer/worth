mod draft_group_read;
use draft_group_read::*;
use worth_query_decl::{worth_program, BranchAuthorization, EntityRef, RebacPolicy};
use worth_query_host::Draft;
use worth_query_ops::OpsDraftAdvancedExt;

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
    let _ = draft.staged_total::<ByCreditLimit>(&worth_query_decl::GroupRef::<Pockets>::new(account,(7,)));
    let _ = foreign.staged_total::<ByPocket>(&worth_query_decl::GroupRef::<Pockets>::new(account,(7,)));
    let _ = draft.staged_total::<ByPocket>(&worth_query_decl::GroupRef::<Pockets>::new(customer,(7,)));
    let _ = draft.insert(hold);
}

fn main() {}
