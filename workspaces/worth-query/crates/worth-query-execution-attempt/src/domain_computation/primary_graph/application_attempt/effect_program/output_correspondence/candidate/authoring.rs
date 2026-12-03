use super::super::super::savepoint::AuthoringSavepoints;
use super::*;
use crate::domain_computation::primary_graph::application_attempt::effect_program::WorthQueryApplicationEffectProgramBuilder;
use std::sync::Arc;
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
        if let Some(undo) = self.authoring.savepoints.undo.last_mut() {
            undo.output_changed(&self.authoring.output_correspondence);
        }
        self.authoring
            .output_correspondence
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
            .authoring
            .output_correspondence
            .prepare_contract::<Schema, Binding::Output>()?;
        if let Some(undo) = self.authoring.savepoints.undo.last_mut() {
            undo.output_changed(&self.authoring.output_correspondence);
        }
        self.authoring.output_correspondence.binding_type = Some(TypeId::of::<Binding>());
        self.authoring.output_correspondence.contract_type = Some(TypeId::of::<Binding::Output>());
        self.authoring
            .output_correspondence
            .expected_roles
            .extend(prepared);
        self.authoring
            .output_correspondence
            .expected_families
            .extend(families);
        Ok(())
    }

    /// Bind `target` under `role`. Public writers build `role` from a
    /// declaration marker, which checks it against the contract at compile
    /// time; the runtime checks here guard the erased use.
    #[inline(always)]
    pub(crate) fn bind_output<Entity>(
        &mut self,
        role: OutputRoleUse,
        target: &WorthQueryApplicationEffectEntity<Schema, Entity>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        self.reserve_effects(0)?;
        OutputCorrespondenceCore {
            candidate: &mut self.authoring.output_correspondence,
            savepoints: &mut self.authoring.savepoints,
            program: &self.authoring.program,
        }
        .bind(role, OutputBindingTarget::from_entity(target))
    }
}

struct OutputCorrespondenceCore<'a> {
    candidate: &'a mut WorthQueryApplicationOutputCorrespondenceCandidate,
    savepoints: &'a mut AuthoringSavepoints,
    program: &'a Arc<()>,
}

impl OutputCorrespondenceCore<'_> {
    fn bind(
        &mut self,
        role: OutputRoleUse,
        target: OutputBindingTarget<'_>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        validate_role_name(&role.name)?;
        let grant = target.created_effect().map_or(self.program, |position| {
            self.savepoints.creation_grant(self.program, position)
        });
        self.candidate
            .validate_binding_target(&role, &target, grant)?;
        if let Some(undo) = self.savepoints.undo.last_mut() {
            undo.output_changed(self.candidate);
        }
        self.candidate.insert_binding_target(role, &target);
        Ok(())
    }
}

pub mod court_doors_for_test;
