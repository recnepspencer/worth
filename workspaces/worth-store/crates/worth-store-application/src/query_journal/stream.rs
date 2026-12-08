/// Closed set of opaque journal streams registered by an application Home.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueryJournalStreamId {
    Obligations,
    Corrections,
    Dispatch,
    Forks,
    BranchCustody,
}

impl QueryJournalStreamId {
    pub(crate) const fn durable_name(self) -> &'static str {
        match self {
            Self::Obligations => "query.obligations",
            Self::Corrections => "query.corrections",
            Self::Dispatch => "query.dispatch",
            Self::Forks => "home.forks",
            Self::BranchCustody => "home.branch-custody",
        }
    }
}
