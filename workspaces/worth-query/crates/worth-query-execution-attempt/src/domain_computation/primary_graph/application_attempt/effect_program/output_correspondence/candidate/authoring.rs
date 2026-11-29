use super::*;
use crate::domain_computation::primary_graph::application_attempt::effect_program::WorthQueryApplicationEffectProgramBuilder;
use worth_query_declaration::facade::{
    application_operation::ApplicationMutationBinding, application_schema::ApplicationSchema,
};

impl<Schema, Operation, Input, Scope>
    WorthQueryApplicationEffectProgramBuilder<Schema, Operation, Input, Scope>
{
    /// Expect the roles and families `Contract` declares, in place of the
    /// operation's own output contract.
    pub fn prepare_output_contract_for_test<Contract>(
        &mut self,
    ) where
        Schema: ApplicationSchema,
        Contract: worth_query_declaration::facade::application_operation::ApplicationMutationOutputContract<Schema>,
{
        if let Some(undo) = self.savepoints.undo.last_mut() {
            undo.output_changed(&self.output_correspondence);
        }
        self.output_correspondence
            .prepare_test_contract::<Schema, Contract>();
    }

    pub(crate) fn prepare_output_contract<Binding>(
        &mut self,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Schema: ApplicationSchema,
        Binding: ApplicationMutationBinding<Schema>,
    {
        self.reserve_effects(0)?;
        let (prepared, families) = self
            .output_correspondence
            .prepare_contract::<Schema, Binding::Output>()?;
        if let Some(undo) = self.savepoints.undo.last_mut() {
            undo.output_changed(&self.output_correspondence);
        }
        self.output_correspondence.binding_type = Some(TypeId::of::<Binding>());
        self.output_correspondence.contract_type = Some(TypeId::of::<Binding::Output>());
        self.output_correspondence.expected_roles.extend(prepared);
        self.output_correspondence
            .expected_families
            .extend(families);
        Ok(())
    }

    /// Bind `target` under `role`. Public writers build `role` from a
    /// declaration marker, which checks it against the contract at compile
    /// time; the runtime checks here guard the erased use.
    pub(crate) fn bind_output<Entity>(
        &mut self,
        role: OutputRoleUse,
        target: &WorthQueryApplicationEffectEntity<Schema, Entity>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        self.reserve_effects(0)?;
        validate_role_name(&role.name)?;
        use super::super::super::EffectEntityBorrowedExt as _;
        let grant = target.borrowed().created_effect.map_or(&self.program, |position| self.creation_grant(position));
        self.output_correspondence.validate_binding(&role, target, grant)?;
        if let Some(undo) = self.savepoints.undo.last_mut() {
            undo.output_changed(&self.output_correspondence);
        }
        self.output_correspondence.insert_binding(role, target);
        Ok(())
    }
}

pub mod court_doors_for_test;
