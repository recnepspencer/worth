use worth_query_decl::facade::{
    application_schema::{ApplicationInvariantCostPosture, ApplicationInvariantScopeTarget},
    WorthQueryInvariant,
};

use super::BankSchema;

/// Every touched journal owns at least two balanced, purpose-consistent postings,
/// each attached to exactly one account.
#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthQueryInvariant)]
#[worth_query(
    schema = BankSchema, id = "BankPostingIntegrity", point = CommitBoundary,
    enforce = BlockCommit, groups(RelationIntegrity),
    provider = "primary-relational-provider", cost = ApplicationInvariantCostPosture::Touched,
    reads(
        ApplicationInvariantScopeTarget::Entity("JournalEntry".into()),
        ApplicationInvariantScopeTarget::Entity("Posting".into()),
        ApplicationInvariantScopeTarget::Entity("Account".into()),
        ApplicationInvariantScopeTarget::Relation("JournalPosting".into()),
        ApplicationInvariantScopeTarget::Relation("PostingAccount".into()),
    ),
    applies(
        ApplicationInvariantScopeTarget::Entity("JournalEntry".into()),
        ApplicationInvariantScopeTarget::Entity("Posting".into()),
        ApplicationInvariantScopeTarget::Relation("JournalPosting".into()),
        ApplicationInvariantScopeTarget::Relation("PostingAccount".into()),
    )
)]
pub struct BankPostingIntegrity;
