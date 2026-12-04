//! The published host paired with the initial program that governed its
//! installation, and with every other program it rostered.

use crate::basis::WorthQueryProductBranchAdmissionRefusalKind as AdmissionRefusal;
use crate::domain_computation::primary_graph::query_obligations::history::durable_retirement::QueryObligationHistoryDurableRetirementExt;
use crate::equality_type_id::EqualityTypeId as TypeId;
use worth_query_execution_contracts::facade::WorthQueryProgramSupportRetirementFailure;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_query::facade::ports::ConditionalRuntimeInstallationDenialInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeBranchLifecycleInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;

use worth_query_declaration::facade::application_program::{
    ApplicationOutputGraphShape, ApplicationProgramDefinition,
};
use worth_query_installation::facade::WorthQueryInstalledApplicationProgram;

use super::supported_program::{
    WorthQuerySupportedProgramHandle, WorthQuerySupportedProgramRecord,
};
use crate::domain_computation::primary_graph::program_occurrence::WorthQueryPresentedProgram;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;

pub use crate::domain_computation::primary_graph::program_occurrence::WorthQueryProgramSupportRetirementReceipt;

/// Runtime paired with the exact validated program that governed installation.
/// Cloning retains this exact installed allocation; it creates no installation or admission proof.
/// Private backing cannot be replaced with a counterfeit runtime.
/// ```compile_fail,E0451
/// use worth_query_execution::facade::application_installation::WorthQueryProgramApplicationRuntime;
/// fn counterfeit<S, P>() -> WorthQueryProgramApplicationRuntime<S, P> {
///     WorthQueryProgramApplicationRuntime { backing: todo!() }
/// }
/// ```
/// Retaining the actual runtime needs no cloned schema or program meaning.
/// ```
/// use worth_query_execution::facade::application_installation::WorthQueryProgramApplicationRuntime;
/// fn keepalive<S, P>(runtime: &WorthQueryProgramApplicationRuntime<S, P>) -> WorthQueryProgramApplicationRuntime<S, P> {
///     runtime.clone()
/// }
/// ```
pub struct WorthQueryProgramApplicationRuntime<Schema, Program> {
    pub(in crate::domain_computation::primary_graph) backing:
        std::sync::Arc<WorthQueryProgramRuntimeBacking<Schema, Program>>,
}

/// One installed allocation shared by dependent operation custody.
pub(in crate::domain_computation::primary_graph) struct WorthQueryProgramRuntimeBacking<
    Schema,
    Program,
> {
    pub(in crate::domain_computation::primary_graph) runtime:
        Option<WorthQueryPrimaryGraphApplicationRuntime<Schema>>,
    /// The installation a rostered view reads through instead of its own.
    pub(in crate::domain_computation::primary_graph) view_of:
        Option<std::sync::Arc<dyn super::rostered_view::InstalledRuntimeOwner<Schema>>>,
    pub(in crate::domain_computation::primary_graph) workflow:
        Option<Box<dyn std::any::Any + Send + Sync>>,
    pub(in crate::domain_computation::primary_graph) program:
        std::sync::Arc<WorthQueryInstalledApplicationProgram<Schema, Program>>,
    pub(in crate::domain_computation::primary_graph) connection_types: Box<[TypeId]>,
    pub(in crate::domain_computation::primary_graph) initial:
        std::sync::Arc<WorthQuerySupportedProgramRecord>,
    pub(in crate::domain_computation::primary_graph) supported:
        Box<[std::sync::Arc<WorthQuerySupportedProgramRecord>]>,
}

impl<S, P>
    crate::domain_computation::primary_graph::application_query::WorthQuerySharedLiveRuntime<S>
    for WorthQueryProgramRuntimeBacking<S, P>
where
    S: worth_query_declaration::facade::application_schema::ApplicationSchema,
    P: ApplicationProgramDefinition<S>,
{
    fn live_runtime(
        &self,
    ) -> &crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntimeInner<S>{
        self.runtime().inner()
    }
}

impl<Schema, Program> WorthQueryProgramRuntimeBacking<Schema, Program> {
    pub(in crate::domain_computation::primary_graph) fn runtime(
        &self,
    ) -> &WorthQueryPrimaryGraphApplicationRuntime<Schema> {
        match &self.view_of {
            Some(owner) => owner.installed_runtime(),
            None => self
                .runtime
                .as_ref()
                .expect("only the live Query owns runtime access"),
        }
    }

    pub(in crate::domain_computation::primary_graph) fn runtime_mut(
        &mut self,
    ) -> &mut WorthQueryPrimaryGraphApplicationRuntime<Schema> {
        self.runtime
            .as_mut()
            .expect("only the live Query owns runtime access")
    }
}

impl<Schema, Program> WorthQueryProgramApplicationRuntime<Schema, Program> {
    pub fn runtime(&self) -> &WorthQueryPrimaryGraphApplicationRuntime<Schema> {
        self.backing.runtime()
    }

    pub fn installed_program(&self) -> &WorthQueryInstalledApplicationProgram<Schema, Program> {
        &self.backing.program
    }

    pub(crate) fn contains_connection_type<Connection: 'static>(&self) -> bool {
        self.backing
            .connection_types
            .contains(&TypeId::of::<Connection>())
    }

    pub fn contains_output_connection<Connection: 'static>(
        &self,
        _: &crate::publication_boundary::WorthQueryProgramPublicationAccess,
    ) -> bool {
        self.contains_connection_type::<Connection>()
    }

    pub fn contains_output_root<Root>(&self) -> bool
    where
        Schema: worth_query_declaration::facade::application_schema::ApplicationSchema,
        Root: ApplicationOutputGraphShape<Schema>,
    {
        self.backing
            .initial
            .root_graph_types
            .contains(&TypeId::of::<Root>())
    }

    pub fn contains_action<Binding: 'static>(&self) -> bool {
        self.backing.program.contains_action_type::<Binding>()
    }

    pub(in crate::domain_computation::primary_graph) fn declares_action_binding(
        &self,
        binding: TypeId,
    ) -> bool {
        self.backing.initial.action_bindings.contains(&binding)
    }

    pub(in crate::domain_computation::primary_graph) fn requires_output_source(
        &self,
        binding: TypeId,
    ) -> bool {
        self.backing
            .initial
            .output_source_bindings
            .contains(&binding)
    }

    /// Resolves this host's initial program against its own support roster.
    ///
    /// A host that rostered no program presents nothing, which is how an
    /// installation that never admitted program meaning refuses program-gated
    /// work instead of inventing an owner for it.
    pub fn presented_program(&self) -> Option<WorthQueryPresentedProgram<'_>> {
        self.backing
            .runtime()
            .installed_program_support()?
            .present(self.backing.program.revision())
    }

    /// Names one other program this host rostered by its authoring type.
    ///
    /// The handle exists only when that program passed rostered installation on
    /// this exact host, so no caller can name meaning the roster never carried.
    pub fn supported_program<Supported>(
        &self,
    ) -> Option<WorthQuerySupportedProgramHandle<'_, Schema, Supported>>
    where
        Schema: worth_query_declaration::facade::application_schema::ApplicationSchema,
        Supported: ApplicationProgramDefinition<Schema> + 'static,
    {
        let record = self
            .backing
            .supported
            .iter()
            .find(|record| record.answers_to(TypeId::of::<Supported>()))?;
        self.backing
            .runtime()
            .installed_program_support()?
            .present(record.revision())?;
        WorthQuerySupportedProgramHandle::rostered(self.backing.runtime(), record)
    }

    /// Removes one rostered program from ordinary host service only after
    /// every live World branch, retained interpretation, and mandatory
    /// adoption-recovery obligation has been inventoried and released.
    pub fn retire_program_support(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        revision: &worth_query_declaration::facade::application_program::ApplicationProgramRevision,
    ) -> Result<WorthQueryProgramSupportRetirementReceipt, WorthQueryProgramSupportRetirementFailure>
    where
        Schema: worth_query_installation::facade::ApplicationSchema,
    {
        use crate::basis::WorthQueryProductBranchAdmissionDenial as BranchDenial;
        use worth_query_installation::facade::WorthQueryProgramSupportRetirementDenial as Denial;

        let support = self.backing.runtime().installed_program_support().ok_or(
            Denial::UnrosteredProgram {
                revision: *revision,
            },
        )?;
        let entry = support
            .rostered_for_recovery(revision)
            .ok_or(Denial::UnrosteredProgram {
                revision: *revision,
            })?;
        let retained_program_bytes = entry.retained_bytes();
        let retirement = support
            .lifecycle()
            .begin_retirement_in_request(execution, revision)?;
        let outcome = (|| {
            let barrier = match self
                .backing
                .runtime()
                .inner
                .runtime
                .product_runtime_ref()
                .activations_ref()
                .begin_program_retirement(revision)
            {
                Ok(barrier) => barrier,
                Err(_) => {
                    return Err(retirement
                        .inventory_unavailable(retained_program_bytes)
                        .into())
                }
            };
            let occurrences = match self
                .backing
                .runtime()
                .inner
                .runtime
                .product_runtime_ref()
                .activations_ref()
                .live_occurrences()
            {
                Ok(occurrences) => occurrences,
                Err(_) => {
                    return Err(retirement
                        .inventory_unavailable(retained_program_bytes)
                        .into())
                }
            };
            let mut current_branches = 0usize;
            for occurrence in occurrences.iter().copied() {
                let selected = match self
                    .backing
                    .runtime()
                    .inner
                    .runtime
                    .product_runtime_ref()
                    .admit_product_occurrence(occurrence)
                {
                    Ok(selected) => selected,
                    Err(
                        BranchDenial::Refused(AdmissionRefusal::RetiredBranch)
                        | BranchDenial::Refused(AdmissionRefusal::IncarnationChanged),
                    ) => continue,
                    Err(BranchDenial::Stopped(stop)) => {
                        let policy = retirement.inventory_unavailable(retained_program_bytes);
                        return Err(WorthQueryProgramSupportRetirementFailure::ReadExecution {
                            stop,
                            inventory: policy
                                .partial_inventory()
                                .expect("partial inventory was recorded")
                                .clone(),
                        });
                    }
                    Err(
                        BranchDenial::Refused(
                            AdmissionRefusal::ExpectedDescriptionVersionUnsupported { .. }
                            | AdmissionRefusal::ExpectedDescriptionNameInvalid
                            | AdmissionRefusal::ForeignPhase
                            | AdmissionRefusal::ObservationStatePoisoned
                            | AdmissionRefusal::OwnerUnavailable
                            | AdmissionRefusal::ForeignOwner
                            | AdmissionRefusal::StaleIncarnation
                            | AdmissionRefusal::ObservationRejected
                            | AdmissionRefusal::ObservationStaleSourceHead
                            | AdmissionRefusal::ObservationCapacityExhausted
                            | AdmissionRefusal::CustodyCapacityExhausted
                            | AdmissionRefusal::ObservationIdentityExhausted
                            | AdmissionRefusal::ProductActivationUnavailable
                            | AdmissionRefusal::ProductActivationRefused(_)
                            | AdmissionRefusal::RelationalBasisUnavailable
                            | AdmissionRefusal::RelationalSnapshotUnavailable
                            | AdmissionRefusal::ActiveSnapshotCapacityExhausted { .. }
                            | AdmissionRefusal::RetentionCapacityExhausted
                            | AdmissionRefusal::RetentionIdentityExhausted
                            | AdmissionRefusal::SnapshotIdentityExhausted
                            | AdmissionRefusal::BridgeSourceUnavailable,
                        )
                        | BranchDenial::BridgeBasis(_)
                        | BranchDenial::Activation(_),
                    ) => {
                        return Err(retirement
                            .inventory_unavailable(retained_program_bytes)
                            .into())
                    }
                };
                let inspection = match crate::domain_computation::primary_graph::product_activation::inspect_selected_program(execution,
                    self.backing.runtime().inner(),
                    selected.relational_basis(),
                ) {
                    Ok(inspection) => inspection,
                    Err(worth_query_execution_contracts::facade::WorthQuerySelectedProgramInspectionDenial::ReadExecution(stop)) => {
                        let policy = retirement.inventory_unavailable(retained_program_bytes);
                        return Err(WorthQueryProgramSupportRetirementFailure::ReadExecution { stop, inventory: policy.partial_inventory().expect("partial inventory was recorded").clone() });
                    }
                    Err(worth_query_execution_contracts::facade::WorthQuerySelectedProgramInspectionDenial::ProgramSupportUnavailable | worth_query_execution_contracts::facade::WorthQuerySelectedProgramInspectionDenial::ProgramActivationUnavailable | worth_query_execution_contracts::facade::WorthQuerySelectedProgramInspectionDenial::ProgramActivationUnreadable | worth_query_execution_contracts::facade::WorthQuerySelectedProgramInspectionDenial::ProgramActivationUnrostered) => return Err(retirement.inventory_unavailable(retained_program_bytes).into()),
                };
                if inspection.revision() == revision {
                    current_branches = match current_branches.checked_add(1) {
                        Some(current_branches) => current_branches,
                        None => {
                            return Err(retirement
                                .inventory_unavailable(retained_program_bytes)
                                .into());
                        }
                    };
                }
            }
            let receipt = retirement.finish(current_branches, retained_program_bytes)?;
            Ok((receipt, barrier))
        })();
        support
            .lifecycle()
            .acknowledge_retirement(execution, revision, outcome.is_ok())?;
        outcome.map(|(receipt, barrier)| {
            barrier.commit();
            receipt
        })
    }
}

impl<Schema, Program> std::ops::Deref for WorthQueryProgramApplicationRuntime<Schema, Program> {
    type Target = WorthQueryPrimaryGraphApplicationRuntime<Schema>;

    fn deref(&self) -> &Self::Target {
        self.backing.runtime()
    }
}

impl<Schema, Program> WorthQueryProgramApplicationRuntime<Schema, Program>
where
    Schema: worth_query_declaration::facade::application_schema::ApplicationSchema,
    Program: ApplicationProgramDefinition<Schema>,
{
    pub fn close_conditional_runtime(
        &mut self,
    ) -> Result<
        crate::domain_computation::primary_graph::WorthQueryConditionalRuntimeInspection,
        crate::domain_computation::primary_graph::WorthQueryConditionalRuntimeInstallationDenial,
    > {
        let backing = std::sync::Arc::get_mut(&mut self.backing).ok_or_else(|| {
            crate::domain_computation::primary_graph::WorthQueryConditionalRuntimeInstallationDenial::from_kind_and_subject(
                crate::domain_computation::primary_graph::WorthQueryConditionalRuntimeInstallationDenialKind::RuntimeKeepaliveRetained,
                "installed program runtime remains retained by another handle",
            )
        })?;
        backing.runtime_mut().close_conditional_runtime()
    }
}

impl<Schema, Program> Clone for WorthQueryProgramApplicationRuntime<Schema, Program> {
    fn clone(&self) -> Self {
        Self {
            backing: std::sync::Arc::clone(&self.backing),
        }
    }
}
#[cfg(test)]
#[path = "program_runtime_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;

#[cfg(test)]
fn collect_owned_inline_type_sizes(census: &mut crate::inline_type_sizes::Census) {
    {
        let mut owner = census.owner::<WorthQueryProgramApplicationRuntime<(), ()>>("workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/application_installation/program/program_runtime.rs", "WorthQueryProgramApplicationRuntime", 128 * 1024);
        owner.field::<std::sync::Arc<WorthQueryProgramRuntimeBacking<(), ()>>>("backing");
    }
}
