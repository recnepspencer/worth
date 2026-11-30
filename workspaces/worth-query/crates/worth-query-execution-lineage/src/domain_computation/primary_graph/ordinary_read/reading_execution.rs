//! Executes one installed reading for an admitted operation.
//!
//! Admission comes first and is never kept. A kept answer is returned only
//! when the branch proves nothing it observed moved. Otherwise the reading
//! observes under a read loan, the loan and the admission end, and the reading
//! computes on what it owns.

use super::super::application_attempt::retained_decision_facts::StorageControl;
use super::super::application_contribution::execution_denial::managed_advancement_denial;
use super::super::invariant_projection::locked_reader::NativeReadAccess;
use super::super::invariant_projection::operation_reader::admitted::{self, SourceAccess};
use super::super::invariant_projection::read_basis::{
    CapturedReadFootprint, ReadFootprintRecorder,
};
use super::super::invariant_projection::work::WorthQueryInvariantProjectionWorkBudget;
use super::super::invariant_projection::{
    admission_denial, WorthQueryInvariantProjectionDenial, WorthQueryInvariantProjectionDenialKind,
    WorthQueryOperationProjectionDenialKind,
};
use super::projection::{InspectProjectionReader, WorthQueryApplicationProjectionAuthority};
use super::reading::WorthQueryReading;
use super::reading_key::ReadingMemoKey;
use super::reading_memo::{InstalledReadingMemo, KeptReading};
use super::reading_table::InstalledReading;
use crate::basis::WorthQueryProductBranchLease;
use crate::domain_computation::execution_runtime::product_world::WorthQueryProductRuntime;
use crate::domain_computation::primary_graph::{
    WorthQueryAdvancementPhase, WorthQueryInvariantEntityIdentity,
    WorthQueryManagedComputationCheckpoint, WorthQueryManagedComputationDenial,
    WorthQueryOperationProjectionDenial,
};
use crate::ports::TypedAdmittedOperationPort;
use serde::Serialize;
use std::any::Any;
use std::cell::RefCell;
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
use worth_relational::facade::publication::{CommitTouchSpan, CommitTouchSpanVerdict};

/// Commits a kept answer is judged across before it counts as a miss.
const MAXIMUM_JUDGED_COMMITS: usize = 256;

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
    /// Complexity: O(log capacity) and O(touches since the kept answer) on a
    /// hit; otherwise the observation and the computation the reading runs.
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
        let InstalledReading { reading, memo } = self
            .readings()
            .and_then(|readings| readings.installed::<Schema, R>())
            .ok_or(Denial::NotInstalled)?;
        let AdmittedReading {
            phase,
            runtime,
            admission,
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
        let product = admission
            .mutation_product()
            .expect("admitted operation retains its selected mutation lease")
            .retained_clone();
        let key = memo
            .map(|memo| {
                ReadingMemoKey {
                    installation: self.graph.installation_contract_digest(),
                    memo: memo.declaration(),
                    admission: &admission,
                    product: &product,
                    parameters,
                }
                .bytes::<Schema, R>()
                .map(|key| (memo, key))
            })
            .transpose()
            .map_err(Denial::Parameters)?;
        if let Some((memo, key)) = &key {
            if let Some(value) = self.kept_answer::<R::Value>(&execution, memo, key, &product) {
                execution.record_work(WorkLedgerEvent::ReadingCacheHit, R::IDENTITY);
                return Ok(value);
            }
        }
        let observed = self
            .observe_admitted(&execution, &admission, &product, |reader, root| {
                reading.observe(reader, root, parameters)
            })
            .map_err(Denial::Projection)?;
        // The loan ended above; nothing of the basis outlives the admission.
        drop(admission);
        drop(product);
        let Observed {
            observation,
            footprint,
            basis,
        } = observed;
        let observation = observation.map_err(Denial::Observation)?;
        execution.record_work(WorkLedgerEvent::ReadingComputed, R::IDENTITY);
        let value =
            Arc::new(compute(phase, runtime, reading, observation).map_err(Denial::Computation)?);
        if let (Some((memo, key)), Some(footprint)) = (key, footprint) {
            memo.insert(
                key,
                KeptReading {
                    basis,
                    footprint: Arc::new(footprint),
                    value: Arc::clone(&value) as Arc<dyn Any + Send + Sync>,
                },
            );
        }
        Ok(value)
    }

    /// The kept answer, when the branch proves it still holds. Anything short
    /// of proof is a miss.
    fn kept_answer<Value: Send + Sync + 'static>(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        memo: &InstalledReadingMemo,
        key: &[u8],
        product: &WorthQueryProductBranchLease,
    ) -> Option<Arc<Value>> {
        let kept = memo.probe(key)?;
        let basis = product.relational_basis().observation().commit_id();
        if kept.basis != basis {
            let verdict = self.graph.with_runtime(execution, |runtime| {
                runtime
                    .publication()
                    .commit_touches()
                    .span_verdict(
                        execution,
                        CommitTouchSpan {
                            after: kept.basis?,
                            through: basis?,
                            maximum_commits: MAXIMUM_JUDGED_COMMITS,
                            intersects: &|touch| kept.footprint.intersects(touch),
                        },
                    )
                    .ok()
            })?;
            if verdict != CommitTouchSpanVerdict::Untouched {
                return None;
            }
            memo.advance(key, &kept, basis);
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

/// Compute on owned data, with no snapshot, loan or admission held.
fn compute<Schema, R>(
    phase: &WorthQueryAdvancementPhase<'_>,
    runtime: &WorthQueryProductRuntime,
    reading: &R,
    observation: R::Observation,
) -> Result<R::Value, WorthQueryManagedComputationDenial<R::Stopped>>
where
    Schema: ApplicationSchema,
    R: WorthQueryReading<Schema>,
{
    let request = phase
        .execution_for(runtime)
        .map_err(|cause| managed_advancement_denial(cause.into()))?;
    request
        .decision_stage(|context| {
            let context = RefCell::new(context);
            let mut charge = |units| context.borrow_mut().checkpoint(units);
            let mut poll = || context.borrow_mut().poll();
            let mut checkpoint = WorthQueryManagedComputationCheckpoint {
                charge: request.has_accounting().then_some(&mut charge),
                poll: &mut poll,
                refused: None,
                native: None,
            };
            checkpoint.poll()?;
            let value = catch_unwind(AssertUnwindSafe(|| {
                reading.compute(observation, &mut checkpoint)
            }))
            .map_err(|_| WorthQueryManagedComputationDenial::Panicked)??;
            checkpoint.poll()?;
            Ok(value)
        })
        .map_err(|cause| managed_advancement_denial(cause.into()))?
}

fn foreign_phase(operation: &str) -> WorthQueryOperationProjectionDenial {
    WorthQueryOperationProjectionDenial::from_invariant(
        WorthQueryInvariantProjectionDenial::from_kind(
            WorthQueryInvariantProjectionDenialKind::ForeignPhase,
        ),
        operation,
    )
}
