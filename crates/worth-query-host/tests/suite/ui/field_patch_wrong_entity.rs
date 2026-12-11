use worth_query_decl::{BoundedString, Disclosed, WorthSchema};
use worth_query_host::{Error, FieldPatch};

#[derive(WorthSchema)]
#[worth(entity = "fence.account")]
pub struct Account {
    pub label: BoundedString<32>,
}

#[derive(WorthSchema)]
#[worth(entity = "fence.customer")]
pub struct Customer {
    pub name: BoundedString<32>,
}

/// The lawful twin: a field of the patched row's own entity.
fn label(patch: &FieldPatch<Account>) -> Result<Option<Disclosed<BoundedString<32>>>, Error> {
    patch.get(Account::LABEL)
}

/// An account's patch read through a customer's field: the handle names
/// the entity.
fn name(patch: &FieldPatch<Account>) -> Result<Option<Disclosed<BoundedString<32>>>, Error> {
    patch.get(Customer::NAME)
}

fn main() {}
