//! Shared application declarations for the two transport suites.
#![forbid(unsafe_code)]
use worth_query_decl::{
    worth_program, BranchAuthorization, RebacPolicy, WorthAction, WorthQuery, WorthRelation,
    WorthSchema,
};
pub use worth_query_decl::{BoundedString, EntityRef};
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

#[derive(WorthQuery)]
#[worth(query="bank.minimum",from=Account,public,order_by(region),select(region,balance,tax),limit=20)]
pub struct Minimum {
    #[worth(on=balance,cmp=">=")]
    pub amount: i64,
}

#[derive(WorthAction)]
#[worth(action="bank.notify",writes(Account),effect=external)]
pub struct Notify {}

#[derive(WorthSchema)]
#[worth(entity = "bank.statement")]
pub struct Statement {
    pub detail: BoundedString<16384>,
}

#[derive(WorthQuery)]
#[worth(query="bank.statements",from=Statement,public,limit=2)]
pub struct Statements;

#[derive(WorthAction)]
#[worth(action = "bank.print", writes(Statement))]
pub struct Print {}

worth_program! {
    pub struct Bank;
    name: "bank",
    entities: [Customer, Account,Statement],
    relations: [BackedBy],
    actions: [Update,Notify,Print],
    queries: [Board,Minimum,Statements],
    authorization: BranchAuthorization::all_from(RebacPolicy::new().inherit_through(BackedBy::RELATION.kind()))
}
