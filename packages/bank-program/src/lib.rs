//! Shared application declarations for the two transport suites.
#![forbid(unsafe_code)]
pub use worth_query_decl::EntityRef;
use worth_query_decl::{
    worth_program, BranchAuthorization, RebacPolicy, WorthAction, WorthQuery, WorthRelation,
    WorthSchema,
};
#[derive(WorthSchema)]
#[worth(entity = "bank.customer")]
pub struct Customer {
    pub number: i64,
}

#[derive(WorthSchema)]
#[worth(entity = "bank.account")]
pub struct Account {
    pub owner: EntityRef<Customer>,
    pub region: i64,
    pub balance: i64,
    pub note: i64,
    #[worth(sensitive)]
    pub tax: i64,
}

#[derive(WorthSchema)]
#[worth(relation = "bank.backed_by", from = Account, to = Account)]
pub struct BackedBy;

#[derive(WorthAction)]
#[worth(action = "bank.update", writes(Customer, Account, BackedBy))]
pub struct Update {}

#[derive(WorthQuery)]
#[worth(query="bank.board",from=Account,public,order_by(region),select(region,balance,tax),limit=20)]
pub struct Board;

worth_program! {
    pub struct Bank;
    name: "bank",
    entities: [Customer, Account],
    relations: [BackedBy],
    actions: [Update],
    queries: [Board],
    authorization: BranchAuthorization::all_from(RebacPolicy::new().inherit_through(BackedBy::RELATION.kind()))
}
