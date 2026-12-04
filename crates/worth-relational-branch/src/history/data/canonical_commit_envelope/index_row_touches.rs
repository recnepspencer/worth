//! Exact live row postings produced during index maintenance of a commit:
//! the incoming-aggregate targets and the reachability-closure ranges it
//! changed. Readmission from durable bytes carries no live posting proof.
use super::{CanonicalCommitEnvelope, RelationalDescriptiveTouch};
use std::sync::OnceLock;
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest, WorkCeilingDenial};

#[derive(Debug, Default)]
pub(crate) struct CommitIndexRowTouches(OnceLock<FundedIndexRowTouches>);

#[derive(Debug)]
struct FundedIndexRowTouches {
    touches: Vec<RelationalDescriptiveTouch>,
    _memory: Option<ExecutionMemoryReservation>,
}

impl CanonicalCommitEnvelope {
    /// Attach the index owner's fully prepared postings before publication.
    pub fn retain_index_row_touches(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        touches: Vec<RelationalDescriptiveTouch>,
    ) -> Result<(), WorkCeilingDenial> {
        let bytes = touches
            .capacity()
            .checked_mul(std::mem::size_of::<RelationalDescriptiveTouch>())
            .ok_or(WorkCeilingDenial::Admission(
                worth_execution::LeaseDenial::ChargedBytesOverflow,
            ))?;
        let memory = if bytes == 0 {
            None
        } else {
            execution.reserve_retained_memory(bytes as u64)?
        };
        assert!(
            self.index_row_touches
                .0
                .set(FundedIndexRowTouches {
                    touches,
                    _memory: memory,
                })
                .is_ok(),
            "index row postings are attached once per publication"
        );
        Ok(())
    }

    pub fn index_row_touches(&self) -> Option<&[RelationalDescriptiveTouch]> {
        self.index_row_touches
            .0
            .get()
            .map(|retained| retained.touches.as_slice())
    }
}
