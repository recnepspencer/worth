//! The custody-free causes an ordered-journal publication stops for.
use std::{error::Error, fmt};

use super::{OrderedJournalDenial, OrderedJournalReadFailure as Read};
use crate::physical_runtime::PhysicalMutationIdempotencyIssuanceDenial as Idempotency;

impl fmt::Display for OrderedJournalDenial {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Shutdown(_) => "the physical runtime is shutting down",
            Self::Unregistered => "the journal is not registered with this Store",
            Self::ServingRequiresInspection => "the physical runtime requires inspection",
        })
    }
}
impl Error for OrderedJournalDenial {}

impl fmt::Display for Idempotency {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Shutdown(_) => "the physical runtime is shutting down",
            Self::DurabilityAuthorityReleased => "the durability authority was released",
            Self::LeaseGenerationExhausted => "idempotency lease generations are exhausted",
        })
    }
}
impl Error for Idempotency {}

impl fmt::Display for Read {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::NotFound { head } => {
                return write!(formatter, "the position is beyond the journal head {head}")
            }
            Self::LimitExceeded { payload_bytes } => {
                return write!(
                    formatter,
                    "the journal entry holds {payload_bytes} bytes, above the read limit"
                )
            }
            Self::EmptyReadBuffer => "the journal read has no output buffer",
            Self::PreviouslyRefused => "the journal read was already refused",
            Self::ForeignReader => "the journal reader belongs to another runtime",
            Self::Execution(_) => "the request stopped the journal read",
            Self::Protection(_) => "journal read protection is unavailable",
            Self::Open(_) => "the journal record could not be opened",
            Self::Stream(_) => "the journal record stream failed",
            Self::Damaged => "a journal record is damaged",
        };
        formatter.write_str(text)
    }
}

impl Error for Read {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Execution(cause) => Some(cause),
            Self::Stream(cause) => Some(cause),
            _ => None,
        }
    }
}
