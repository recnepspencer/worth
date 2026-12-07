//! Capture one installed reading's owned observation and exact dependency footprint.
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};

use worth_execution::{ExecutionAllocationPolicy, ExecutionRequest};
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_relational::facade::history::CommitId;

use super::super::super::{
    application_attempt::retained_decision_facts::StorageControl,
    ordinary_read::projection::{
        InspectProjectionReader, WorthQueryApplicationProjectionAuthority,
    },
    ordinary_read::reading_execution::AppliedReadingImage,
    WorthQueryInvariantEntityIdentity,
};
use super::super::{
    admission_denial,
    locked_reader::NativeReadAccess,
    read_basis::{CapturedReadFootprint, ReadFootprintRecorder},
    work::WorthQueryInvariantProjectionWorkBudget,
    WorthQueryInvariantProjectionDenial, WorthQueryOperationProjectionDenial,
};
use super::admitted::{self, SourceAccess};
use crate::{basis::WorthQueryProductBranchLease, ports::TypedAdmittedOperationPort};

/// What a read loan left behind: owned values only.
pub(in crate::domain_computation::primary_graph) struct Observed<Observation> {
    pub(crate) observation: Observation,
    /// `None` when some answer depended on more than addresses can say.
    pub(crate) footprint: Option<CapturedReadFootprint>,
    pub(crate) basis: Option<CommitId>,
}

impl<Schema: ApplicationSchema> WorthQueryApplicationProjectionAuthority<Schema> {
    /// Run one observation under a read loan that ends before this returns.
    pub(in crate::domain_computation::primary_graph) fn observe_admitted<A, Output>(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        admission: &A,
        product: &WorthQueryProductBranchLease,
        applied: Option<AppliedReadingImage<'_>>,
        observed_sample: Option<crate::domain_computation::primary_graph::ordinary_read::observed::ObservedReadingSample>,
        observe: impl FnOnce(
            &mut InspectProjectionReader<'_, '_, Schema, A::Operation>,
            &WorthQueryInvariantEntityIdentity<Schema, A::Scope>,
        ) -> Output,
    ) -> Result<Observed<Output>, WorthQueryOperationProjectionDenial>
    where
        A: TypedAdmittedOperationPort<Schema>,
    {
        let refused = |denial: WorthQueryInvariantProjectionDenial| {
            WorthQueryOperationProjectionDenial::from_invariant(denial, admission.operation())
        };
        let basis = product.relational_basis();
        let snapshot = self
            .graph
            .with_runtime(execution, |runtime| {
                runtime
                    .snapshots()
                    .snapshot_for_observation(&basis.observation())
                    .map_err(admission_denial::from_snapshot_admission_denial)
            })
            .map_err(refused)?;
        let recorder = ReadFootprintRecorder::default();
        let access = applied.map_or(NativeReadAccess::AcquireRecorded(&recorder), |image| {
            NativeReadAccess::Applied(image.before, image.current, None)
        });
        let read = catch_unwind(AssertUnwindSafe(|| {
            self.read_native_with_access(
                execution,
                admission.projection_work_budget().map_or_else(
                    WorthQueryInvariantProjectionWorkBudget::unbounded,
                    WorthQueryInvariantProjectionWorkBudget::bounded,
                ),
                basis,
                &snapshot,
                access,
                move |reader| {
                    reader.observed_sample = observed_sample;
                    let (output, _reads) = admitted::project(
                        self,
                        reader,
                        admission,
                        product,
                        observe,
                        SourceAccess::none(),
                    );
                    output
                },
                StorageControl::new(
                    ExecutionAllocationPolicy::SystemAllocation,
                    Some(admission.publication_request()),
                )
                .with_execution(*execution),
            )
        }));
        self.graph.release_query_snapshot(&snapshot);
        let read = read.unwrap_or_else(|panic| resume_unwind(panic));
        Ok(Observed {
            observation: read.map_err(refused)?.output,
            footprint: applied.is_none().then(|| recorder.finish()).flatten(),
            basis: basis.observation().commit_id(),
        })
    }
}
