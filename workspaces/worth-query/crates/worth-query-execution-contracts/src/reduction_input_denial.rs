use worth_foundational::facade::PartitionIdentity;

/// Why the reduction refused the map's identities or values. Each is its own
/// cause, as execution names it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryReductionInputDenial {
    /// An access-key map cannot be advanced as keyless retained work.
    RetainedRunRequiresKeyless,
    /// The requested removal names no successful native slot.
    RetainedRunUnknownRemoval { partition: PartitionIdentity },
    /// A slot cannot be both replaced and removed in one native advance.
    RetainedRunChangedAndRemoved { partition: PartitionIdentity },
    /// The identities were not sorted and unique.
    IdentitiesNotCanonical,
    /// The map gave a different number of values than identities.
    ValueCountMismatch,
    /// The values did not cover the identities the reduction holds.
    CoverageMismatch,
    /// A value named a partition the reduction does not hold.
    UnknownPartition { partition: PartitionIdentity },
    /// A value named a partition the reduction already holds a value for.
    PartitionAlreadyPresent { partition: PartitionIdentity },
}
