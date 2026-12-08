//! The one refusal type of `worth-id`.

use std::fmt;

use crate::{HomeId, HomeIncarnation};

/// Why an identity-level operation refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// A [`crate::NonEmpty`] was requested from an empty sequence.
    Empty,
    /// A canonical sequence was not strictly ascending at `position`.
    NotCanonical { position: usize },
    /// A fence from another home was presented.
    ForeignHome { expected: HomeId, presented: HomeId },
    /// A fence from an older or newer incarnation of the same home was presented.
    StaleIncarnation {
        current: HomeIncarnation,
        presented: HomeIncarnation,
    },
    /// A stamp or incarnation counter would wrap.
    CounterExhausted,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str(
                "the sequence is empty; a NonEmpty needs at least one element, so build it with NonEmpty::new(first, rest)",
            ),
            Self::NotCanonical { position } => write!(
                f,
                "element {position} is not strictly greater than its predecessor; sort and deduplicate with CanonicalUniqueVec::from_unsorted before persisting"
            ),
            Self::ForeignHome {
                expected,
                presented,
            } => write!(
                f,
                "fence belongs to home {presented} but this home is {expected}; route the request to the home that issued it"
            ),
            Self::StaleIncarnation { current, presented } => write!(
                f,
                "fence names incarnation {} but the home is at incarnation {}; discard work from the superseded process and re-read current state",
                presented.get(),
                current.get()
            ),
            Self::CounterExhausted => f.write_str(
                "an identity counter reached its maximum; open a new recovery epoch or home incarnation before continuing",
            ),
        }
    }
}

impl std::error::Error for Error {}
