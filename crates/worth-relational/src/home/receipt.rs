//! What a publication answers: the receipt of a committed delta, or why
//! nothing — or possibly something — was published.

use worth_id::{BranchId, CommitId};

use crate::commit::CommitStage;
use crate::derived::DerivedReport;
use crate::Error;

/// What a committed delta did.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Receipt {
    pub(crate) commit: Option<CommitId>,
    pub(crate) branch: Option<BranchId>,
    pub(crate) lsn: u64,
    pub(crate) stamp: worth_id::Stamp,
    pub(crate) effects: Vec<u64>,
    pub(crate) derived: DerivedReport,
    pub(crate) stages: Vec<CommitStage>,
    pub(crate) affected: usize,
}

impl Receipt {
    /// The commit published, or the branch head moved to.
    pub fn commit(&self) -> Option<CommitId> {
        self.commit
    }

    pub fn branch(&self) -> Option<BranchId> {
        self.branch
    }

    /// The WAL position of the record; `0` when nothing was written.
    pub fn lsn(&self) -> u64 {
        self.lsn
    }

    pub fn stamp(&self) -> worth_id::Stamp {
        self.stamp
    }

    /// The ids of the effects the delta enqueued.
    pub fn effects(&self) -> &[u64] {
        &self.effects
    }

    /// Whether anything was published.
    pub fn changed(&self) -> bool {
        self.lsn != 0
    }

    /// What settling the commit's derived outputs did.
    pub fn derived(&self) -> DerivedReport {
        self.derived
    }

    /// The commit pipeline's stages this commit ran, in order.
    pub fn stages(&self) -> &[CommitStage] {
        &self.stages
    }

    /// How many partitions the commit's writes reach through relations
    /// without the action having opened them.
    pub fn affected_scopes(&self) -> usize {
        self.affected
    }
}

/// What became of a commit. A refusal before the WAL append proves the
/// home unchanged; a failure after it leaves the outcome to recovery.
#[derive(Debug)]
pub enum CommitOutcome {
    Committed(Receipt),
    ProvenNoEffect(Error),
    Indeterminate(Error),
}

impl CommitOutcome {
    pub(super) fn append_failure(error: Error) -> Self {
        if matches!(
            error,
            Error::Store(worth_store::Error::ArchivePressure | worth_store::Error::TooLarge { .. })
        ) {
            Self::ProvenNoEffect(error)
        } else {
            Self::Indeterminate(error)
        }
    }
    pub fn into_result(self) -> Result<Receipt, Error> {
        match self {
            Self::Committed(receipt) => Ok(receipt),
            Self::ProvenNoEffect(error) | Self::Indeterminate(error) => Err(error),
        }
    }

    pub fn is_committed(&self) -> bool {
        matches!(self, Self::Committed(_))
    }
}

impl Receipt {
    /// The receipt of a delta that published nothing.
    pub(crate) fn unchanged() -> Self {
        Self {
            commit: None,
            branch: None,
            lsn: 0,
            stamp: worth_id::Stamp::ZERO,
            effects: Vec::new(),
            derived: DerivedReport::default(),
            stages: Vec::new(),
            affected: 0,
        }
    }
}
