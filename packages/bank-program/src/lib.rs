//! Shared application declarations for the two transport suites.
#![forbid(unsafe_code)]
use worth_query_decl::{
    worth_program, BranchAuthorization, RebacPolicy, SecretField, WorthAction, WorthQuery,
    WorthRelation, WorthSchema,
};
pub use worth_query_decl::{BoundedString, EntityRef};
#[derive(WorthSchema)]
#[worth(entity = "bank.customer", structural)]
pub struct Customer {
    pub number: i64,
}

#[derive(WorthSchema)]
#[worth(entity = "bank.account")]
pub struct Account {
    #[worth(weak_ref = "customer of record when the account was opened")]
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

#[derive(Debug, PartialEq, worth_query_decl::WorthBinaryValue)]
#[worth(namespace = "bank.document", structural)]
pub struct Document {
    pub pages: u32,
}
#[derive(WorthSchema)]
#[worth(entity = "bank.attachment")]
pub struct Attachment {
    pub file: Option<worth_query_decl::BlobField<Document>>,
}

#[derive(WorthAction)]
#[worth(
    action = "bank.update",
    writes(Customer, Account, BackedBy, Attachment)
)]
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

/// A safe deposit box: its combination is sealed, and revealed only to a
/// caller who proves a fresh authentication.
#[derive(WorthSchema)]
#[worth(entity = "bank.safe")]
pub struct Safe {
    pub combination: Option<SecretField<BoundedString<64>>>,
}

#[derive(WorthAction)]
#[worth(action = "bank.seal", writes(Safe))]
pub struct Seal {}

#[derive(Clone, Copy, Debug, Eq, PartialEq, worth_query_decl::WorthAbilities)]
#[worth(abilities = "bank.operations")]
pub enum Operations {
    Replicate,
}

worth_program! {
    pub struct Bank;
    name: "bank",
    entities: [Customer, Account, Statement, Attachment, Safe],
    relations: [BackedBy],
    actions: [Update,Notify,Print,Seal],
    queries: [Board,Minimum,Statements],
    abilities: [Operations],
    authorization: BranchAuthorization::all_from(RebacPolicy::new().inherit_through(BackedBy::RELATION.kind()))
}
