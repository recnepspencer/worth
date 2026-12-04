//! Resolve one occurrence-bound program owner.
use super::*;
use crate::basis::WorthQueryProductBranchAdmissionRefusalKind as AdmissionRefusal;
use worth_query_execution_contracts::facade::WorthQuerySelectedProgramOwnerDenial;

impl<Schema, Program> WorthQueryProgramApplicationRuntime<Schema, Program>
where
    Schema: ApplicationSchema,
{
    /// Resolves the installed commit owner carried by one exact branch.
    ///
    /// ```compile_fail,E0451
    /// use worth_query_execution::facade::application_installation::WorthQuerySelectedProgramOwner;
    ///
    /// fn a_revision_cannot_forge_an_owner<Schema>() {
    ///     let _owner = WorthQuerySelectedProgramOwner::<Schema> {
    ///         runtime: todo!(),
    ///         revision: todo!(),
    ///         action_bindings: &[],
    ///         output_source_bindings: &[],
    ///         root_graph_types: &[],
    ///         connection_order: todo!(),
    ///         action_inventory: todo!(),
    ///     };
    /// }
    /// ```
    pub fn selected_program_owner(
        &self,
        selected: &crate::domain_computation::primary_graph::WorthQuerySelectedProductOperation<
            '_,
            Schema,
        >,
    ) -> Result<WorthQuerySelectedProgramOwner<'_, Schema>, WorthQuerySelectedProgramOwnerDenial>
    {
        self.runtime().selected_program_owner(selected)
    }
}

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// Resolves the same installed owner from a plain application's selected branch.
    pub fn selected_program_owner(
        &self,
        selected: &crate::domain_computation::primary_graph::WorthQuerySelectedProductOperation<
            '_,
            Schema,
        >,
    ) -> Result<WorthQuerySelectedProgramOwner<'_, Schema>, WorthQuerySelectedProgramOwnerDenial>
    {
        if !std::ptr::eq(selected.application(), self) {
            return Err(WorthQuerySelectedProgramOwnerDenial::ProductSelection(
                crate::basis::WorthQueryProductBranchAdmissionDenial::Refused(
                    AdmissionRefusal::ForeignOwner,
                ),
            ));
        }
        let inspection = selected
            .inspect_selected_program()
            .map_err(WorthQuerySelectedProgramOwnerDenial::Inspection)?;
        let revision = inspection.revision();
        let record = self
            .installed_program_support()
            .and_then(|support| support.native_program(revision))
            .map(|record| {
                crate::domain_computation::primary_graph::attempt_ports::downcast_supported_program(
                    record.as_ref(),
                )
            })
            .ok_or(WorthQuerySelectedProgramOwnerDenial::InstalledOwnerUnavailable)?;
        Ok(WorthQuerySelectedProgramOwner {
            runtime: self,
            revision: record.revision(),
            action_bindings: &record.action_bindings,
            output_source_bindings: &record.output_source_bindings,
            root_graph_types: &record.root_graph_types,
            connection_order: record.installed.connection_order(),
            action_inventory: record.installed.action_inventory(),
        })
    }
}

impl<Schema: ApplicationSchema> WorthQuerySelectedProgramOwner<'_, Schema> {
    pub fn resolve_action<Binding, Action>(
        &self,
    ) -> Result<
        &worth_query_declaration::facade::application_program::ApplicationActionDeclaration,
        worth_query_installation::facade::WorthQueryActionResolutionDenial,
    >
    where
        Binding: ApplicationMutationBinding<Schema>,
        Action: worth_query_declaration::facade::application_program::ApplicationAction<
            Schema,
            Binding,
        >,
    {
        self.action_inventory
            .resolve_action::<Schema, Binding, Action>()
    }
}

impl<Schema: ApplicationSchema> WorthQuerySelectedProgramOwner<'_, Schema> {
    pub fn resolve_declared_action<Binding: ApplicationMutationBinding<Schema>>(
        &self,
        declared: &worth_query_declaration::facade::application_program::ApplicationActionDeclaration,
    ) -> Result<
        &worth_query_declaration::facade::application_program::ApplicationActionDeclaration,
        worth_query_installation::facade::WorthQueryActionResolutionDenial,
    > {
        self.action_inventory
            .resolve_declared_action::<Schema, Binding>(declared)
    }
}

impl<Schema> WorthQuerySelectedProgramOwner<'_, Schema> {
    /// Scheduling meaning of the program selected at C, including rostered revisions.
    pub fn connection_order(
        &self,
    ) -> &worth_query_declaration::facade::application_program::ApplicationProgramConnectionOrder
    {
        self.connection_order
    }
}
