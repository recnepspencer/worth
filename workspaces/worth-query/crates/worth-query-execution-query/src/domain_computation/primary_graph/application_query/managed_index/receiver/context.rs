//! Full Parent admission precedes any Source, provider, or retained-root lookup.
use super::*;
use crate::domain_computation::primary_graph::{
    application_query::{
        authorized_read::{admit_before_callback, refresh_governed_authorization},
        one_shot::{
            outcome::material::{retain_scope, MaterialCompletion},
            plan_admission::validate_one_shot_plan,
        },
        WorthQueryApplicationBasisSelectionIdentity, WorthQueryObservedScopeSelector,
    },
    WorthQuerySelectedProductOperation,
};
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductObservationLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeBranchLifecycleInternalPort as _;
use worth_query_installation::facade::WorthQueryInstalledManagedIndexParent;

pub struct ParentContext<'a, S> {
    pub association: WorthQueryInstalledManagedIndexParent,
    pub selected: WorthQuerySelectedProductOperation<'a, S>,
    /// Fresh branch-head selection for Source authorization when `selected` is
    /// a pinned historical snapshot (`PinnedSnapshot.lean`).
    head_security: Option<WorthQuerySelectedProductOperation<'a, S>>,
    pub selector: Arc<WorthQueryObservedScopeSelector>,
    pub(super) audience: Option<super::super::super::row_audience::RowAudience>,
    maintained_one_shot: bool,
}
impl<S: ApplicationSchema> ParentContext<'_, S> {
    pub(super) fn maintained_read_security(
        &self,
    ) -> Option<&WorthQuerySelectedProductOperation<'_, S>> {
        self.head_security
            .as_ref()
            .or_else(|| self.maintained_one_shot.then_some(&self.selected))
    }

    /// Pin Live history first, then observe the real current World occurrence.
    pub fn recheck_current(
        &self,
        application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    ) -> Result<(), ReceiverCause> {
        let current = application
            .outputs
            .output_demands
            .admit_with_observation_room(|| {
                application
                    .product_runtime
                    .admit_product_occurrence(self.selected.product().product_branch().occurrence())
            })?;
        if current
            .observation()
            .compare(self.selected.product().observation())
            .is_err()
        {
            return Err(ReceiverCause::Refused(Refusal::StaleImage));
        }
        Ok(())
    }
}

pub fn prepare<'a, S: ApplicationSchema, B: ApplicationQueryBinding<S>>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    application: &'a WorthQueryPrimaryGraphApplicationRuntime<S>,
    binding: &WorthQueryInstalledApplicationQueryBinding<S, B>,
    plan: &mut BoundPlan<'_, S, B>,
    allocation: &Arc<SourceFactsAllocation>,
) -> Result<ParentContext<'a, S>, ReceiverCause> {
    prepare_with_mode(execution, application, binding, plan, allocation, false)
}

/// Prepares a managed-index parent read. Branch-head authorization ALWAYS runs
/// before any root lookup (`PinnedSnapshot.lean: unauthorized_branch_denied_before_lookup`).
/// When `allow_pinned_maintained` is true and the index is natively maintained,
/// a pinned historical observation on the same branch incarnation serves from
/// its genuine pinned `RelationalBranchRoot` instead of refusing `UnsupportedMode`.
fn prepare_with_mode<'a, S: ApplicationSchema, B: ApplicationQueryBinding<S>>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    application: &'a WorthQueryPrimaryGraphApplicationRuntime<S>,
    binding: &WorthQueryInstalledApplicationQueryBinding<S, B>,
    plan: &mut BoundPlan<'_, S, B>,
    allocation: &Arc<SourceFactsAllocation>,
    allow_pinned_maintained: bool,
) -> Result<ParentContext<'a, S>, ReceiverCause> {
    if !std::ptr::eq(binding.query(), plan.query) {
        return Err(ReceiverCause::Refused(Refusal::ForeignBinding));
    }
    if plan.controls.lane()
        != worth_query_admission::facade::application_query::WorthQueryApplicationQueryLane::OneShot
    {
        return Err(ReceiverCause::Refused(Refusal::UnsupportedMode));
    }
    validate_one_shot_plan(execution, application, plan).map_err(ReceiverCause::Read)?;
    refresh_governed_authorization(execution, application, plan).map_err(|cause| {
        ReceiverCause::Read(one_shot::map_authorized_read_denial(
            cause,
            plan.query.name(),
        ))
    })?;
    let audience = admit_before_callback(execution, application, plan).map_err(|cause| {
        ReceiverCause::Read(one_shot::map_authorized_read_denial(
            cause,
            plan.query.name(),
        ))
    })?;
    let storage = MaterialCompletion::new(execution, allocation);
    let association = application
        .installed_schema()
        .installed_managed_index_parent(binding, &mut |work, bytes| {
            storage.work(work)?;
            allocation.claim(execution, bytes)
        })
        .map_err(ReceiverCause::Installation)?
        .ok_or(ReceiverCause::Refused(Refusal::NotIndexParent))?;
    let basis = plan
        .graph_work
        .query_basis()
        .ok_or(ReceiverCause::Refused(Refusal::ForeignContext))?;
    let WorthQueryApplicationBasisSelectionIdentity::Product(product) = basis.selection() else {
        return Err(ReceiverCause::Refused(Refusal::UnsupportedMode));
    };
    let admit_basis_charge = |observed: &worth_runtime_world::facade::ProductBranchObservation| {
        let bytes = super::super::super::WorthQueryApplicationBasisIdentity::retained_basis_clone_heap_bytes(
            observed.basis().relational_basis(),
        )
        .ok_or(worth_relational::facade::transactions::RelationalExecutionDenialCause::ChargedBytesOverflow)?;
        storage.work(bytes)?;
        allocation
            .claim(execution, bytes)
            .map_err(ReceiverCause::Execution)
    };
    // The occurrence token is Copy. Query-owned retained-basis copies are
    // admitted at their actual selected-observation owner before allocation.
    let mut selected = application
        .on_branch(product.product_branch())
        .select_for_managed_index(execution, &admit_basis_charge)?;
    let maintained_one_shot = allow_pinned_maintained
        && application
            .retain_primary_graph_integration_handle()
            .is_some_and(|graph| {
                graph
                    .layout_ref()
                    .managed_source(&association.definition().parts().name)
                    .is_some()
            });
    if audience.is_some() && !maintained_one_shot {
        return Err(ReceiverCause::Refused(Refusal::UnsupportedMode));
    }
    let mut head_security = None;
    if !plan.graph_work.admits_managed_product(
        selected.product().read_lease_ref(),
        &mut |units| storage.work(units),
        || worth_relational::facade::transactions::RelationalExecutionDenialCause::WorkCounterOverflow,
    )? {
        if maintained_one_shot
            && let Some(pinned) = plan.graph_work.retained_product_observation()
            && pinned.observation().lifecycle_incarnation() == product.product_branch().occurrence()
        {
            let retained = application
                .on_branch(product.product_branch())
                .select_retained_for_managed_index(execution, &pinned, &admit_basis_charge)?;
            head_security = Some(std::mem::replace(&mut selected, retained));
        }
        if !plan.graph_work.admits_managed_product(
            selected.product().read_lease_ref(),
            &mut |units| storage.work(units),
            || worth_relational::facade::transactions::RelationalExecutionDenialCause::WorkCounterOverflow,
        )? {
            return Err(ReceiverCause::Refused(Refusal::UnsupportedMode));
        }
    }
    let selector =
        retain_scope(execution, plan.scope, plan.query.name()).map_err(ReceiverCause::Read)?;
    Ok(ParentContext {
        association,
        selected,
        head_security,
        selector,
        audience,
        maintained_one_shot,
    })
}

/// Keep the Parent's data snapshot and reselect the head when the Source's
/// authorization basis advances before admission. Every attempt uses the
/// same request lease and allocation.
pub(super) fn with_maintained_read<'a, S: ApplicationSchema, B: ApplicationQueryBinding<S>, Read>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    application: &'a WorthQueryPrimaryGraphApplicationRuntime<S>,
    binding: &WorthQueryInstalledApplicationQueryBinding<S, B>,
    plan: &mut BoundPlan<'_, S, B>,
    allocation: &Arc<SourceFactsAllocation>,
    mut read: impl FnMut(&BoundPlan<'_, S, B>, ParentContext<'a, S>) -> Result<Read, ReceiverCause>,
) -> Result<Read, ReceiverCause> {
    const MAX_SOURCE_AUTHORIZATION_RETRIES: usize = 8;

    let mut retries = MAX_SOURCE_AUTHORIZATION_RETRIES;
    loop {
        let attempt = prepare_with_mode(execution, application, binding, plan, allocation, true)
            .and_then(|context| read(plan, context));
        match attempt {
            Err(cause) if retries > 0 && read_basis_stale(&cause) => retries -= 1,
            outcome => return outcome,
        }
    }
}

fn read_basis_stale(cause: &ReceiverCause) -> bool {
    use super::super::denial::WorthQueryManagedIndexDenialCause as Cause;
    use one_shot::WorthQueryApplicationOneShotDenialKind as Read;
    use worth_query_execution_contracts::facade::{
        WorthQueryOperationAuthorizationDenialKind as Authorization,
        WorthQueryOperationAuthorizationRefusalKind as Refusal,
        WorthQueryProductBranchAdmissionDenial as ProductDenial,
        WorthQueryProductBranchAdmissionRefusalKind as ProductRefusal,
    };
    use super::super::super::WorthQueryApplicationQueryAdmissionDenialKind as Admission;
    use worth_query_execution_lineage::facade::ports::ManagedIndexCausePort as _;

    match cause.cause() {
        Cause::Product(ProductDenial::Refused(ProductRefusal::ObservationStaleSourceHead)) => true,
        Cause::QueryAdmission(denial) => matches!(
            denial.kind(),
            Admission::Authorization(Authorization::Refused(Refusal::StaleAuthorization))
        ),
        Cause::QueryRead(denial) => matches!(
            denial.kind(),
            Read::Authorization(Authorization::Refused(
                Refusal::StaleAuthorization
                    | Refusal::ProductSecurityBasis(ProductRefusal::ObservationStaleSourceHead)
            ))
        ),
        _ => false,
    }
}
