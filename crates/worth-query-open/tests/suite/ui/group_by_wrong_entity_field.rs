use worth_query_decl::{BoundedString, WorthQuery, WorthEntity};
use worth_query_decl::lowering::{WorthQuery, WorthEntity};
use worth_query_host::{LivePage, LiveGroup};

#[derive(WorthEntity)]
#[worth(name = "fence.account")]
pub struct Account {
    pub region: BoundedString<8>,
    pub amount: i64,
}

#[derive(WorthEntity)]
#[worth(name = "fence.customer")]
pub struct Customer {
    pub country: BoundedString<8>,
}

#[derive(WorthQuery)]
#[worth(name = "fence.accounts", from = Account, public, order_by(region))]
pub struct Accounts;

/// The lawful twin: a field of the query's own entity.
fn by_region<P>(live: LivePage<P, Accounts>) -> LiveGroup<P, Accounts, BoundedString<8>> {
    live.grouped(Account::REGION, Account::AMOUNT)
}

/// An account query grouped by a customer's field: the key names the
/// entity it belongs to.
fn by_country<P>(live: LivePage<P, Accounts>) -> LiveGroup<P, Accounts, BoundedString<8>> {
    live.grouped(Customer::COUNTRY, Account::AMOUNT)
}

fn main() {}
