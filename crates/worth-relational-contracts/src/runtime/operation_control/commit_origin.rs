/// How the commit under validation came to hold its records.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RelationalCommitOrigin {
    /// The commit's records were authored by this operation.
    #[default]
    Authored,
    /// An installed application owner admitted the transfer of records already
    /// authored elsewhere. The receipt describes judgment without authorizing a
    /// new transaction.
    BranchSettlement(RelationalBranchSettlementOrigin),
}

/// Description produced from sealed settlement admission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RelationalBranchSettlementOrigin(pub(super) ());
