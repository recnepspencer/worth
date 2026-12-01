//! Why a durable medium did not report a publication durable.
use std::{error::Error, sync::Arc};

use crate::execution::denial_cause::RelationalExecutionDenialCause;

/// What stopped a medium's publication, in the terms a publisher acts on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RelationalDurableMediumStop {
    /// The entry is larger than the medium makes durable in one publication.
    /// A smaller transaction may publish.
    EntryTooLarge {
        entry_bytes: u64,
        maximum_bytes: u64,
    },
    /// The medium's bounded admission has no room for the entry now.
    CapacityExhausted,
    /// Another publication holds the medium.
    Busy,
    /// The publishing request stopped.
    Request(RelationalExecutionDenialCause),
    /// The publication deadline elapsed or cannot be represented.
    DeadlineElapsed,
    /// The medium does not currently admit publications.
    Unavailable,
    /// The position is occupied, or is not the medium's next position.
    PositionConflict,
    /// The medium's storage refused or lost the publication.
    Storage,
}

/// A medium's stop together with the provider's own cause for it.
///
/// Clones share one cause, and equality compares the stop and that shared
/// cause.
#[derive(Debug, Clone)]
pub struct RelationalDurableMediumFailure {
    stop: RelationalDurableMediumStop,
    cause: Option<Arc<dyn Error + Send + Sync>>,
}

impl RelationalDurableMediumFailure {
    pub const fn new(stop: RelationalDurableMediumStop) -> Self {
        Self { stop, cause: None }
    }

    /// Retain the provider's evidence behind `stop` as the error source.
    pub fn caused_by(
        stop: RelationalDurableMediumStop,
        cause: impl Error + Send + Sync + 'static,
    ) -> Self {
        Self {
            stop,
            cause: Some(Arc::new(cause)),
        }
    }

    pub const fn stop(&self) -> RelationalDurableMediumStop {
        self.stop
    }

    pub fn cause(&self) -> Option<&(dyn Error + 'static)> {
        self.cause
            .as_deref()
            .map(|cause| cause as &(dyn Error + 'static))
    }

    /// The stop and each retained cause, outermost first.
    pub fn explanation(&self) -> String {
        let mut text = self.to_string();
        let mut cause = self.cause();
        while let Some(current) = cause {
            text.push_str(": ");
            text.push_str(&current.to_string());
            cause = current.source();
        }
        text
    }
}

impl From<RelationalDurableMediumStop> for RelationalDurableMediumFailure {
    fn from(stop: RelationalDurableMediumStop) -> Self {
        Self::new(stop)
    }
}

impl PartialEq for RelationalDurableMediumFailure {
    fn eq(&self, other: &Self) -> bool {
        self.stop == other.stop
            && match (&self.cause, &other.cause) {
                (Some(left), Some(right)) => Arc::ptr_eq(left, right),
                (None, None) => true,
                _ => false,
            }
    }
}
impl Eq for RelationalDurableMediumFailure {}
