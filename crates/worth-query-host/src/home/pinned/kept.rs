//! What a preview computes, held until everything it read is released.
use std::sync::{Arc, PoisonError};
use worth_relational::ReadingKey;

use super::{Fence, Pinned};
use crate::memo::{Answers, Cached};
use crate::Error;

impl Pinned {
    /// Whether what is computed here is recorded with its dependencies, to
    /// answer later readings: anywhere but in a write attempt, and in a
    /// preview nothing can land from under the same key.
    pub(crate) fn records(&self) -> bool {
        match &self.fence {
            Fence::Head => true,
            Fence::Attempt(_) => self.kept.is_some(),
            Fence::Confined(source) => source.records(),
        }
    }

    /// Only completed answers whose ancestors allowed retention on this pin.
    pub(crate) fn kept(&self, key: &ReadingKey) -> Option<Arc<Cached>> {
        Some(self.kept.as_ref()?.read().ok()?.get(key)?.cached.clone())
    }

    /// Holds `answers` of this preview for its release.
    pub(crate) fn keep(&self, answers: Answers) {
        if let Some(kept) = &self.kept {
            let mut kept = kept.write().unwrap_or_else(PoisonError::into_inner);
            kept.extend(answers);
        }
    }

    /// Hands what this preview kept to the home, now that it was released.
    pub(crate) fn release_kept(&self) -> Result<(), Error> {
        for completed in self.pending.lock()?.drain(..) {
            completed.release();
        }
        let Some(kept) = &self.kept else {
            return Ok(());
        };
        let answers = std::mem::take(&mut *kept.write()?);
        if !answers.is_empty() {
            let basis = self.held().basis();
            self.core.memo.lock()?.keep_preview(basis, answers);
        }
        Ok(())
    }
}
