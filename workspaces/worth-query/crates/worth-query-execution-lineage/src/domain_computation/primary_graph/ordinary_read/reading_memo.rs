//! The bounded, ephemeral answers one installed reading keeps per home, held
//! in the shared [`KeptAnswers`] store.

use super::super::invariant_projection::read_basis::{KeptAnswer, KeptAnswers};
use super::reading_key::ReadingMemoAddress;
use std::any::Any;
use std::num::NonZeroUsize;
use std::sync::Arc;
use worth_relational::facade::history::CommitId;

/// Whose answer a kept reading may be shown to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryReadingDisclosure {
    /// One answer serves every principal the read operation admits.
    Admitted,
    /// Each principal keeps and sees only its own answers.
    Principal,
}

/// A reading's declared memo: how many answers it keeps, and for whom.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorthQueryReadingMemo {
    capacity: NonZeroUsize,
    disclosure: WorthQueryReadingDisclosure,
}

impl WorthQueryReadingMemo {
    /// Keeps at most `capacity` answers, least recently used out first.
    ///
    /// # Panics
    /// When `capacity` is zero; the derive rejects that while it expands.
    pub const fn capacity(capacity: usize) -> Self {
        match NonZeroUsize::new(capacity) {
            Some(capacity) => Self {
                capacity,
                disclosure: WorthQueryReadingDisclosure::Admitted,
            },
            None => panic!("a reading memo keeps at least one answer"),
        }
    }

    /// Scopes every kept answer to the principal it was disclosed to.
    pub const fn disclosed_per_principal(self) -> Self {
        Self {
            disclosure: WorthQueryReadingDisclosure::Principal,
            ..self
        }
    }

    pub const fn disclosure(self) -> WorthQueryReadingDisclosure {
        self.disclosure
    }
}

/// One reading's kept answer, its value erased to the reading's own type.
pub type KeptReading = KeptAnswer<dyn Any + Send + Sync>;

/// One installed reading's answers.
pub struct InstalledReadingMemo {
    declaration: WorthQueryReadingMemo,
    answers: KeptAnswers<Arc<ReadingMemoAddress>, dyn Any + Send + Sync>,
}

impl InstalledReadingMemo {
    pub fn new(declaration: WorthQueryReadingMemo) -> Self {
        Self {
            declaration,
            answers: KeptAnswers::new(declaration.capacity),
        }
    }

    pub const fn declaration(&self) -> WorthQueryReadingMemo {
        self.declaration
    }

    /// The answer kept at this occurrence and for this request, now the most recently used.
    pub(super) fn probe(&self, key: &ReadingMemoAddress) -> Option<Arc<KeptReading>> {
        self.answers.probe(key)
    }

    /// Record that `proved` still holds at `basis`, unless it was replaced.
    pub(super) fn advance(
        &self,
        key: &ReadingMemoAddress,
        proved: &Arc<KeptReading>,
        basis: Option<CommitId>,
    ) {
        self.answers.advance(key, proved, basis);
    }

    /// Keep one answer, replacing any under the same key.
    pub(super) fn insert(&self, key: ReadingMemoAddress, kept: KeptReading) {
        self.answers.insert(Arc::new(key), kept);
    }
}
