//! What a publication answers: the receipt of a committed delta, or why
//! nothing — or possibly something — was published.

pub use super::publish::Receipt;
use crate::Error;

/// What became of a commit. A refusal before the WAL append proves the
/// home unchanged; a failure after it leaves the outcome to recovery.
#[derive(Debug)]
pub enum CommitOutcome {
    Committed(Receipt),
    ProvenNoEffect(Error),
    Indeterminate(Error),
}

impl CommitOutcome {
    pub fn into_result(self) -> Result<Receipt, Error> {
        match self {
            Self::Committed(receipt) => Ok(receipt),
            Self::ProvenNoEffect(error) => Err(error),
            Self::Indeterminate(error) => Err(Error::OutcomeUnknown(Box::new(error))),
        }
    }

    pub fn is_committed(&self) -> bool {
        matches!(self, Self::Committed(_))
    }
}
