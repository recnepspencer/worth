use worth_query_decl::facade::{
    application_schema::{ApplicationInvariantCostPosture, ApplicationInvariantScopeTarget},
    WorthQueryInvariant,
};

use super::BankSchema;

/// No customer account's postings sum below zero. Two debits admitted on
/// separate branches each see enough funds on their own, so the rule judges
/// the merged ledger's incoming posting sum at the commit boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthQueryInvariant)]
#[worth_query(
    schema = BankSchema, id = "BankNonNegativeBalance", point = CommitBoundary,
    enforce = BlockCommit, groups(SchemaCompliance, RelationIntegrity),
    provider = "primary-relational-provider", cost = ApplicationInvariantCostPosture::Touched,
    reads(
        ApplicationInvariantScopeTarget::Entity("Account".into()),
        ApplicationInvariantScopeTarget::Entity("Posting".into()),
        ApplicationInvariantScopeTarget::Relation("PostingAccount".into()),
    ),
    applies(
        ApplicationInvariantScopeTarget::Entity("Account".into()),
        ApplicationInvariantScopeTarget::Entity("Posting".into()),
        ApplicationInvariantScopeTarget::Relation("PostingAccount".into()),
    )
)]
pub struct BankNonNegativeBalance;
