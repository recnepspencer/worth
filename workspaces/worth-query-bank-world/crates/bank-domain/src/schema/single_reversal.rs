use worth_query_decl::facade::{
    application_schema::{ApplicationInvariantCostPosture, ApplicationInvariantScopeTarget},
    WorthQueryInvariant,
};

use super::BankSchema;

/// A journal is reversed at most once. A reversal admitted on one branch and
/// another of the same journal on a second each see it unreversed, so the rule
/// judges the merged ledger rather than either reversal.
#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthQueryInvariant)]
#[worth_query(
    schema = BankSchema, id = "BankSingleReversal", point = CommitBoundary,
    enforce = BlockCommit, groups(RelationIntegrity),
    provider = "primary-relational-provider", cost = ApplicationInvariantCostPosture::Touched,
    reads(
        ApplicationInvariantScopeTarget::Entity("JournalEntry".into()),
        ApplicationInvariantScopeTarget::Relation("JournalReversal".into()),
    ),
    applies(
        ApplicationInvariantScopeTarget::Entity("JournalEntry".into()),
        ApplicationInvariantScopeTarget::Relation("JournalReversal".into()),
    )
)]
pub struct BankSingleReversal;
