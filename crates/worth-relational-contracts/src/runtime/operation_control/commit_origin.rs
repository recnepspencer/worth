/// How the commit under validation came to hold its records, as the
/// committing caller declares it. Relational neither infers nor records it;
/// installed invariants observe it unchanged.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RelationalCommitOrigin {
    /// One operation authored the commit's records, or the caller declared
    /// nothing else.
    #[default]
    Authored,
    /// The commit settles history already authored elsewhere onto its
    /// target: a merge, a cherry-pick, a revert, or an archived commit
    /// authored again. Its records may carry stamps their original
    /// operations wrote, and it may span many of them.
    BranchSettlement,
}
