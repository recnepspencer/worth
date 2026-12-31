//! Shared application declarations for the two transport suites.
#![forbid(unsafe_code)]
use worth_query_decl::{
    worth_program, BranchAuthorization, RebacPolicy, SecretField, WorthAction, WorthEffect,
    WorthEntity, WorthQuery,
};
pub use worth_query_decl::{BoundedString, EntityRef, Label};
#[derive(WorthEntity)]
#[worth(name = "bank.customer", structural)]
pub struct Customer {
    pub number: i64,
}

#[derive(WorthEntity)]
#[worth(name = "bank.account")]
pub struct Account {
    #[worth(weak_ref = "customer of record when the account was opened")]
    pub owner: EntityRef<Customer>,
    pub region: i64,
    pub balance: i64,
    pub note: i64,
    #[worth(sensitive)]
    pub tax: i64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "bank.backed_by", from = Account, to = Account)]
pub struct BackedBy;

#[derive(Debug, PartialEq, worth_query_decl::WorthBinaryValue)]
#[worth(name = "bank.document", structural)]
pub struct Document {
    pub pages: u32,
}
#[derive(WorthEntity)]
#[worth(name = "bank.attachment")]
pub struct Attachment {
    pub file: Option<worth_query_decl::BlobField<Document>>,
}

#[derive(WorthAction)]
#[worth(name = "bank.update", writes(Customer, Account, BackedBy, Attachment))]
pub struct Update {}

#[derive(WorthQuery)]
#[worth(name="bank.board",from=Account,public,order_by(region),select(region,balance,tax),limit=20)]
pub struct Board;

#[derive(WorthQuery)]
#[worth(name="bank.minimum",from=Account,public,order_by(region),select(region,balance,tax),limit=20)]
pub struct Minimum {
    #[worth(on=balance,cmp=">=")]
    pub amount: i64,
}

#[derive(worth_query_decl::WorthBinaryValue, WorthEffect)]
#[worth(name = "bank.alert_one", destination = 7, operation = 1)]
pub struct AlertOne {
    pub sequence: u64,
}

#[derive(worth_query_decl::WorthBinaryValue, WorthEffect)]
#[worth(name = "bank.alert_two", destination = 7, operation = 2)]
pub struct AlertTwo {
    pub sequence: u64,
}

#[derive(WorthAction)]
#[worth(name="bank.notify",writes(Account),effect=external)]
pub struct Notify {}

#[derive(WorthEntity)]
#[worth(name = "bank.statement")]
pub struct Statement {
    pub detail: Label<16384>,
}

#[derive(WorthQuery)]
#[worth(name="bank.statements",from=Statement,public,limit=2)]
pub struct Statements;

#[derive(WorthAction)]
#[worth(name = "bank.print", writes(Statement))]
pub struct Print {}

/// A safe deposit box: its combination is sealed, and revealed only to a
/// caller who proves a fresh authentication.
#[derive(WorthEntity)]
#[worth(name = "bank.safe")]
pub struct Safe {
    pub combination: Option<SecretField<BoundedString<64>>>,
}

#[derive(WorthAction)]
#[worth(name = "bank.seal", writes(Safe))]
pub struct Seal {}

#[derive(Clone, Copy, Debug, Eq, PartialEq, worth_query_decl::WorthAbilities)]
#[worth(name = "bank.operations")]
pub enum Operations {
    Replicate,
}

worth_program! {
    pub struct Bank;
    name: "bank",
    declare: [
        Customer, Account, Statement, Attachment, Safe,
        BackedBy,
        Update, Notify, Print, Seal,
        AlertOne, AlertTwo,
        Board, Minimum, Statements,
        Operations,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new().inherit_through::<BackedBy>())
}
