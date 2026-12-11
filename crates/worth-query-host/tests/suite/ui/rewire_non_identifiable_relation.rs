use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, RelationId,
    WorthAction, WorthSchema,
};
use worth_query_host::{Draft, Error};

#[derive(WorthSchema)]
#[worth(entity = "fence.customer")]
pub struct Customer {
    pub name: BoundedString<8>,
}

#[derive(WorthSchema)]
#[worth(entity = "fence.account")]
pub struct Account {
    pub name: BoundedString<8>,
}

#[derive(WorthSchema)]
#[worth(relation = "fence.guarantees", from = Customer, to = Account, identifiable)]
pub struct Guarantees {
    pub cap: i64,
}

#[derive(WorthSchema)]
#[worth(relation = "fence.owns", from = Customer, to = Account)]
pub struct Owns;

#[derive(WorthAction)]
#[worth(action = "fence.teller", writes(Customer, Account, Guarantees, Owns))]
pub struct Teller {}

worth_program! {
    pub struct Bank;
    name: "fence.bank",
    entities: [Customer, Account],
    relations: [Guarantees, Owns],
    actions: [Teller],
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
