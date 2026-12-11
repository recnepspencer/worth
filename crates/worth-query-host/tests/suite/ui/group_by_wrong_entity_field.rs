use worth_query_decl::{BoundedString, WorthQuery, WorthSchema};
use worth_query_host::{GroupBy, Live};

#[derive(WorthSchema)]
#[worth(entity = "fence.account")]
pub struct Account {
    pub region: BoundedString<8>,
}

#[derive(WorthSchema)]
#[worth(entity = "fence.customer")]
pub struct Customer {
    pub country: BoundedString<8>,
}

#[derive(WorthQuery)]
#[worth(query = "fence.accounts", from = Account, public, order_by(region))]
pub struct Accounts;

/// The lawful twin: a field of the query's own entity.
fn by_region<P>(live: Live<P, Accounts>) -> GroupBy<P, Accounts, BoundedString<8>> {
    live.group_by(Account::REGION)
}

/// An account query grouped by a customer's field: the key names the
/// entity it belongs to.
fn by_country<P>(live: Live<P, Accounts>) -> GroupBy<P, Accounts, BoundedString<8>> {
    live.group_by(Customer::COUNTRY)
}

fn main() {}
