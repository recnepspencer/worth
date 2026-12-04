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
    estimated_bytes: NonZeroUsize,
}

impl WorthQueryReadingMemo {
    /// Keeps at most `capacity` answers and `estimated_bytes` retained bytes.
    /// Least recently used answers are evicted before admitting a new answer.
    ///
    /// # Panics
    /// When either limit is zero.
    pub const fn bounded(capacity: usize, estimated_bytes: usize) -> Self {
        match (
            NonZeroUsize::new(capacity),
            NonZeroUsize::new(estimated_bytes),
        ) {
            (Some(capacity), Some(estimated_bytes)) => Self {
                capacity,
                estimated_bytes,
                disclosure: WorthQueryReadingDisclosure::Admitted,
            },
            _ => panic!("a reading memo requires positive count and byte limits"),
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
            answers: KeptAnswers::bounded(declaration.capacity, declaration.estimated_bytes),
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
    pub(super) fn insert(&self, key: ReadingMemoAddress, kept: KeptReading, value_bytes: usize) {
        let bytes = key
            .retained_bytes()
            .saturating_add(kept.retained_bytes())
            .saturating_add(value_bytes);
        let bytes = NonZeroUsize::new(bytes).expect("the kept value has backing");
        self.answers.insert_charged(Arc::new(key), kept, bytes);
    }
}
