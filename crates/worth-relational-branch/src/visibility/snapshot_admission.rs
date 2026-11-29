#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelationalSnapshotAdmissionDenial {
    ForeignRuntime {
        expected_runtime_instance_id: u64,
        actual_runtime_instance_id: u64,
    },
    ActiveSnapshotCapacityExhausted {
        maximum_active_snapshots: usize,
    },
    SnapshotIdentityExhausted,
}

impl std::fmt::Display for RelationalSnapshotAdmissionDenial {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str(match self {
            Self::ForeignRuntime { .. } => "snapshot belongs to another Relational runtime",
            Self::ActiveSnapshotCapacityExhausted { .. } => "active snapshot capacity exhausted",
            Self::SnapshotIdentityExhausted => "snapshot identity exhausted",
        })
    }
}

impl std::error::Error for RelationalSnapshotAdmissionDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}

pub enum CurrentBranchSnapshotAdmissionDenial {
    Basis(crate::branch::basis_denial::RelationalBranchBasisDenial),
    Snapshot(RelationalSnapshotAdmissionDenial),
    CurrentVersionUnavailable,
}

impl std::fmt::Debug for CurrentBranchSnapshotAdmissionDenial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Basis(cause) => f.debug_tuple("Basis").field(cause).finish(),
            Self::Snapshot(cause) => f.debug_tuple("Snapshot").field(cause).finish(),
            Self::CurrentVersionUnavailable => f.write_str("CurrentVersionUnavailable"),
        }
    }
}
