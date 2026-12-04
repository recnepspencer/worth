//! Executes one installed reading for an admitted operation.
//!
//! Admission comes first and is never kept. A kept answer is returned only
//! when the branch proves nothing it observed moved. Otherwise the reading
//! observes under a read loan, the loan and the admission end, and the reading
//! computes on what it owns.

use super::super::application_attempt::retained_decision_facts::StorageControl;
use super::super::application_contribution::computation::unplaced::run_unplaced_computation;
use super::super::invariant_projection::locked_reader::NativeReadAccess;
use super::super::invariant_projection::operation_reader::admitted::{self, SourceAccess};
use super::super::invariant_projection::read_basis::{
    CapturedReadFootprint, ReadFootprintRecorder,
};
use super::super::invariant_projection::work::WorthQueryInvariantProjectionWorkBudget;
use super::super::invariant_projection::{
    admission_denial, WorthQueryInvariantProjectionDenial, WorthQueryOperationProjectionDenialKind,
};
use super::projection::{InspectProjectionReader, WorthQueryApplicationProjectionAuthority};
use super::reading::WorthQueryReading;
use super::reading_key::{ReadingMemoAddress, ReadingMemoKey};
use super::reading_memo::InstalledReadingMemo;
use super::reading_table::InstalledReading;
use crate::basis::WorthQueryProductBranchLease;
use crate::domain_computation::execution_runtime::product_world::WorthQueryProductRuntime;
use crate::domain_computation::primary_graph::invariant_projection::admission_denial::WorthQueryInvariantProjectionDenialKind;
use crate::ports::TypedAdmittedOperationPort;
use serde::Serialize;
use std::any::Any;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::Arc;
use worth_execution::{ExecutionAllocationPolicy, ExecutionRequest, WorkLedgerEvent};
use worth_query_declaration::facade::application_schema::{
    ApplicationSchema, ApplicationValueEncodeDenial,
};
use worth_query_execution_runtime::facade::ports::{
    AdvancementPhaseInternalPort as _, ProductBranchLeaseInternalPort as _,
};
use worth_relational::facade::history::CommitId;
use {
    crate::domain_computation::primary_graph::{
        WorthQueryInvariantEntityIdentity, WorthQueryManagedComputationDenial,
        WorthQueryOperationProjectionDenial,
    },
    worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase,
};

/// Why an installed reading returned no answer. Nothing was kept or written.
#[derive(Debug)]
pub enum WorthQueryReadingDenial<Stopped> {
    /// No configured contribution installed this reading.
    NotInstalled,
    /// The parameters have no canonical encoding to file an answer under.
    Parameters(ApplicationValueEncodeDenial),
    /// The read loan was refused before or while it observed.
    Projection(WorthQueryOperationProjectionDenial),
    /// The reading stopped while it observed.
    Observation(Stopped),
    /// The reading stopped, panicked or was interrupted while it computed.
    Computation(WorthQueryManagedComputationDenial<Stopped>),
}

worth_query_admission::query_denial_report!(
    impl [Stopped: std::fmt::Debug + Send + Sync + 'static] WorthQueryReadingDenial<Stopped>,
    "query.execution.reading",
    "The reading returned no answer.",
    match {
        Self::NotInstalled => (NotFound),
        Self::Parameters(cause) => (InvalidInput; cause),
        Self::Projection(cause)
            if cause.kind() == WorthQueryOperationProjectionDenialKind::WorkBudgetExceeded => (Exhausted; cause),
        Self::Projection(cause) if cause.authorization_denial().is_some() => (Authorization; cause),
        Self::Projection(cause) => (Unavailable; cause),
        Self::Observation(_) => (Conflict),
        Self::Computation(cause) => (from cause),
    }
);

/// One admitted request for one installed reading.
pub struct AdmittedReading<'a, A, Parameters> {
    pub phase: &'a WorthQueryAdvancementPhase<'a>,
    pub runtime: &'a WorthQueryProductRuntime,
    pub admission: A,
    pub retained: Option<&'a WorthQueryProductBranchLease>,
    pub parameters: &'a Parameters,
}

/// What a read loan left behind: owned values only.
struct Observed<Observation> {
    observation: Observation,
    /// `None` when some answer depended on more than addresses can say.
    footprint: Option<CapturedReadFootprint>,
    basis: Option<CommitId>,
}

impl<Schema: ApplicationSchema> WorthQueryApplicationProjectionAuthority<Schema> {
    /// The answer of reading `R` at the admitted basis.
    ///
    /// A hit checks the memo's addresses regardless of intervening history.
    /// A miss runs the observation and the computation the reading declares.
    pub fn read_admitted_reading<R, A>(
        &self,
        request: AdmittedReading<'_, A, R::Parameters>,
    ) -> Result<Arc<R::Value>, WorthQueryReadingDenial<R::Stopped>>
    where
        R: WorthQueryReading<Schema>,
        R::Parameters: Serialize,
        R::Value: Send + Sync + 'static,
        A: TypedAdmittedOperationPort<Schema, Operation = R::Operation, Scope = R::Scope>,
    {
        use WorthQueryReadingDenial as Denial;
        let readings = self.readings().ok_or(Denial::NotInstalled)?;
        let InstalledReading { reading, memo } = readings
            .installed::<Schema, R>()
            .ok_or(Denial::NotInstalled)?;
        let AdmittedReading {
            phase,
            runtime,
            admission,
            retained,
            parameters,
        } = request;
        admission
            .validate_projection_authority(
                self.runtime_authority,
                &self.binding_identity,
                &self.installed_operations,
            )
            .map_err(Denial::Projection)?;
        let execution = phase
            .request_for_source(self.graph.relational_runtime_instance_id())
            .map_err(|_| Denial::Projection(foreign_phase(admission.operation())))?;
        let product = retained.unwrap_or_else(|| {
            admission
                .mutation_product()
                .expect("admitted operation retains its selected mutation lease")
        });
        let key = memo
            .map(|memo| {
                ReadingMemoKey {
                    installation: self.graph.installation_contract_digest(),
                    memo: memo.declaration(),
                    admission: &admission,
                    product,
                    parameters,
                }
                .address::<Schema, R>()
                .map(|key| (memo, key))
            })
            .transpose()
            .map_err(Denial::Parameters)?;
        if let Some((memo, key)) = &key {
            if let Some(value) = Self::kept_answer::<R::Value>(memo, key, product) {
                execution.record_work(WorkLedgerEvent::ReadingCacheHit, R::IDENTITY);
                return Ok(value);
            }
        }
        let observed = self
            .observe_admitted(&execution, &admission, product, |reader, root| {
                reading.observe(reader, root, parameters)
            })
            .map_err(Denial::Projection)?;
        let branch = key.as_ref().map(|_| {
            product
                .relational_basis()
                .observation()
                .identity()
                .branch_id()
                .clone()
        });
        // Release the admission after the graph loan and before computing.
        drop(admission);
        let Observed {
            observation,
            footprint,
            basis,
        } = observed;
        let observation = observation.map_err(Denial::Observation)?;
        execution.record_work(WorkLedgerEvent::ReadingComputed, R::IDENTITY);
        let value = Arc::new(
            run_unplaced_computation(phase, runtime, |checkpoint| {
                reading.compute(observation, checkpoint)
            })
            .map_err(Denial::Computation)?,
        );
        if let (Some((memo, key)), Some(branch), Some(footprint)) = (key, branch, footprint)
            && let Some(bytes) = R::memo_footprint(&value)
        {
            let value_bytes = bytes.saturating_add(
                worth_foundational::allocation_layout::arc_bytes::<R::Value>()
                    .expect("live reading answer layout"),
            );
            if !readings.epochs.is_listening() {
                self.graph.with_runtime(&execution, |runtime| {
                    readings
                        .epochs
                        .listen(runtime.publication().commit_touches());
                });
            }
            memo.insert(
                key,
                &readings.epochs,
                (branch, basis),
                footprint,
                Arc::clone(&value) as Arc<dyn Any + Send + Sync>,
                value_bytes,
            );
        }
        Ok(value)
    }

    /// The kept answer, when the branch proves it still holds. Anything short
    /// of proof is a miss.
    fn kept_answer<Value: Send + Sync + 'static>(
        memo: &InstalledReadingMemo,
        key: &ReadingMemoAddress,
        product: &WorthQueryProductBranchLease,
    ) -> Option<Arc<Value>> {
        let kept = memo.probe(key)?;
        let basis = product.relational_basis().observation().commit_id();
        if !kept.holds_at(basis) {
            return None;
        }
        Arc::clone(&kept.value).downcast().ok()
    }

    /// Run one observation under a read loan that ends before this returns.
    fn observe_admitted<A, Output>(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        admission: &A,
        product: &WorthQueryProductBranchLease,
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
        let read = catch_unwind(AssertUnwindSafe(|| {
            self.read_native_with_access(
                execution,
                admission.projection_work_budget().map_or_else(
                    WorthQueryInvariantProjectionWorkBudget::unbounded,
                    WorthQueryInvariantProjectionWorkBudget::bounded,
                ),
                basis,
                &snapshot,
                NativeReadAccess::AcquireRecorded(&recorder),
                |reader| {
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
            footprint: recorder.finish(),
            basis: basis.observation().commit_id(),
        })
    }
}

fn foreign_phase(operation: &str) -> WorthQueryOperationProjectionDenial {
    WorthQueryOperationProjectionDenial::from_invariant(
        WorthQueryInvariantProjectionDenial::from_kind(
            WorthQueryInvariantProjectionDenialKind::ForeignPhase,
        ),
        operation,
    )
}
