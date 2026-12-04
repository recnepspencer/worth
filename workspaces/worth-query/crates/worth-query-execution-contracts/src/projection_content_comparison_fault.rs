#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectionContentComparisonFault {
    CapacityOverflow,
    AllocationFailed,
    ContentInconsistency,
}

impl ProjectionContentComparisonFault {
    pub fn into_native(
        self,
    ) -> worth_relational::facade::transactions::RelationalExecutionDenialCause {
        use worth_relational::facade::transactions::RelationalExecutionDenialCause as Native;
        match self {
            Self::CapacityOverflow => Native::ChargedBytesOverflow,
            Self::AllocationFailed => Native::AllocationFailed,
            Self::ContentInconsistency => Native::ContentInconsistency,
        }
    }
}
