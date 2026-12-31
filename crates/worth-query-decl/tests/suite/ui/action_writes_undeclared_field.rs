use worth_query_decl::{BoundedString, WorthAction, WorthEntity, lowering::WritesField};
use worth_query_decl::lowering::{FieldRef, WorthAction, WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "fence.account")]
pub struct Account {
    pub label: BoundedString<8>,
    pub note: BoundedString<8>,
    pub limit: i64,
}

#[derive(WorthAction)]
#[worth(name = "fence.relabel", writes(Account::LABEL, Account::NOTE))]
pub struct Relabel {}

/// What a field write door asks of an action before it writes `field`.
fn writes<A: WritesField<E, F>, E, T, const F: u16>(_field: FieldRef<E, T, F>) {}

fn main() {
    writes::<Relabel, _, _, _>(Account::LABEL);
    writes::<Relabel, _, _, _>(Account::NOTE);
    writes::<Relabel, _, _, _>(Account::LIMIT);
}
