//! What a preview computes, held until everything it read is released.
use std::sync::PoisonError;

use super::{Fence, Pinned};
use crate::memo::Answers;
use crate::Error;

impl Pinned {
    /// Whether what is computed here is recorded with its dependencies, to
    /// answer later readings: anywhere but in a write attempt, and in a
    /// preview nothing can land from under the same key.
    pub(crate) fn records(&self) -> bool {
        match &self.fence {
            Fence::Head => true,
            Fence::Attempt => self.kept.is_some(),
            Fence::Confined(source) => source.records(),
        }
    }

    /// Holds `answers` of this preview for its release.
    pub(crate) fn keep(&self, answers: Answers) {
        if let Some(kept) = &self.kept {
            let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
            kept.extend(answers);
        }
    }

    /// Hands what this preview kept to the home, now that it was released.
    pub(crate) fn release_kept(&self) -> Result<(), Error> {
        let Some(kept) = &self.kept else {
            return Ok(());
        };
        let answers = std::mem::take(&mut *kept.lock()?);
        if !answers.is_empty() {
            let basis = self.held().basis();
            self.core.memo.lock()?.keep_preview(basis, answers);
        }
        Ok(())
    }
}
