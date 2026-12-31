use worth_query_decl::{worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthEntity};
use worth_query_decl::lowering::{RelationId, WorthAction, WorthEntity};
use worth_query_host::{Draft, Error};
use worth_query_ops::OpsDraftAdvancedExt;

#[derive(WorthEntity)]
#[worth(name = "fence.customer")]
pub struct Customer {
    pub name: BoundedString<8>,
}

#[derive(WorthEntity)]
#[worth(name = "fence.account")]
pub struct Account {
    pub name: BoundedString<8>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "fence.guarantees", from = Customer, to = Account, identifiable)]
pub struct Guarantees {
    pub cap: i64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "fence.owns", from = Customer, to = Account)]
pub struct Owns;

#[derive(WorthAction)]
#[worth(name = "fence.teller", writes(Customer, Account, Guarantees, Owns))]
pub struct Teller {}

worth_program! {
    pub struct Bank;
    name: "fence.bank",



    declare: [Customer, Account, Teller, Guarantees, Owns],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

type Ends = (EntityRef<Customer>, EntityRef<Account>);

/// The lawful twin: an identifiable relation's edge is rewired by its id.
fn rewire_guarantee(
    draft: &mut Draft<'_, Bank, Teller>,
    id: RelationId<Guarantees>,
    (from, to): Ends,
) -> Result<(), Error> {
    draft.rewire(id, from, to)
}

fn rewire_ownership(
    draft: &mut Draft<'_, Bank, Teller>,
    id: RelationId<Owns>,
    (from, to): Ends,
) -> Result<(), Error> {
    draft.rewire(id, from, to)
}

fn main() {}
