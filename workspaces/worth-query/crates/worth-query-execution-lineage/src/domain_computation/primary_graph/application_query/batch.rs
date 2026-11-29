//! Pure batch resource denial enum.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryApplicationQueryBatchResourceDenial {
    ItemLimit { required: usize, maximum: usize },
    CounterOverflow,
    AllocationFailed,
    ForeignPlan,
    UnplannedRead,
    PlanningFrozen,
}

worth_query_admission::query_denial_report!(
    WorthQueryApplicationQueryBatchResourceDenial, "query.query_batch.resource", "The query batch could not reserve its execution resources.",
    match {
        Self::ItemLimit{..} | Self::AllocationFailed => (Exhausted),
        Self::CounterOverflow | Self::UnplannedRead | Self::PlanningFrozen => (Defect),
        Self::ForeignPlan => (Authorization),
    }
);
