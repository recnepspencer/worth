use std::{path::Path, sync::Arc};

use worth_execution::MonotonicClock;
use worth_store_physical_backend::ReadOnlyArtifactTree;

use crate::physical_runtime::{ScrubBudget, ScrubCursor, ScrubStepDenial, ScrubStepReport};

/// Read-only scrub of an existing Store. Run against a closed directory or
/// stable copy. The live Home entry point instead pins its selected root.
pub struct DirectoryScrub {
    pub(crate) media: ReadOnlyArtifactTree,
    pub(crate) binding: Arc<()>,
    pub(crate) clock: MonotonicClock,
}

impl DirectoryScrub {
    pub fn open(path: &Path) -> Result<Self, ScrubStepDenial> {
        Ok(Self {
            media: ReadOnlyArtifactTree::open(path).map_err(ScrubStepDenial::Directory)?,
            binding: Arc::new(()),
            clock: MonotonicClock::system(),
        })
    }

    pub fn scrub_step(
        &self,
        cursor: Option<ScrubCursor>,
        budget: ScrubBudget,
    ) -> Result<ScrubStepReport, ScrubStepDenial> {
        ScrubCursor::step_directory(self, cursor, budget)
    }
}
