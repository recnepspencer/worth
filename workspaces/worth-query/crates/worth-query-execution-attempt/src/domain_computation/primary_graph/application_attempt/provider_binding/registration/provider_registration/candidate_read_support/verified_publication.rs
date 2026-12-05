//! Select clean prerequisite publications from the wave's existing retained-read index.
use super::*;
use worth_relational::facade::{
    mvcc::RelationalRequiredOutputPublication,
    runtime::{RelationalAppliedCandidateReadIdentity, RelationalPinnedRead, RelationalRuntime},
    snapshots::SnapshotHandle,
};

impl CandidateReadSupports {
    pub(in crate::domain_computation::primary_graph) fn verified_publication(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &RelationalRuntime,
        before: &SnapshotHandle,
        reads: &[ParentRead],
        family: &str,
        scope: EntityId,
        pin: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
    ) -> Result<Option<RelationalRequiredOutputPublication>, Denial> {
        let mut selected = None;
        for read in reads {
            charge_scan(
                execution,
                "settled upstream publication",
                log_work(self.by_read.len()),
            )?;
            let Some(&slot) = self.by_read.get(&read.0) else {
                continue;
            };
            let entry = &self.values[slot];
            let CandidateReadSupport::Parent(parent) = &entry.support else {
                unreachable!("retained parent index")
            };
            if entry.window_end.is_some() || entry.source != scope || parent.subject() != family {
                continue;
            }
            if let Some(publication) = parent.verified_publication().filter(|_| {
                pin.candidate_identity()
                    .includes_assembly_prefix(parent.pin().candidate_identity())
            }) {
                if pin.candidate_identity() != parent.pin().candidate_identity()
                    && parent
                        .changed_fact(execution, runtime, before, parent.pin(), pin)?
                        .is_some()
                {
                    continue;
                }
                if selected
                    .as_ref()
                    .is_some_and(|prior: &RelationalRequiredOutputPublication| {
                        !prior.same_origin(publication)
                    })
                {
                    return Err(Denial::new(Kind::RetainedSourceStorageDenied, family));
                }
                selected = Some(publication.clone());
            }
        }
        Ok(selected)
    }
}
